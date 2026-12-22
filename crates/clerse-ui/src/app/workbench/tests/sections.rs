//! A chat's section, wired (C23-C31): a new branch joins it as a tile and the camera fits it; its
//! title, edges and gutters arrange it in one `canvas.set` and one undo step each.
use super::windows::head_of;
use super::*;
use crate::canvas::section::{self, GAP};
use crate::derive::{EMPTY_WIN, NO_CHAT};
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

/// C15, C30: a second chat nobody has arranged yet (derived: no stored section) is dragged by its
/// own title tab, which stands below the first chat's section; the release stores that chat's
/// section, moved by the drag, and leaves the first chat's alone.
#[gpui::test]
fn a_derived_chats_title_drags_its_section_and_saves_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        for n in [node(3, None, Role::User), node(4, Some(3), Role::Assistant)] {
            l.model.apply(Event::NodeCreated { node: n });
        }
        l.dirty = true;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    sent(&wb, cx);
    let (first, second) = wb.read_with(cx, |t, _| {
        let of = |chat| {
            (t.scene.sections.iter())
                .find(|s| s.tiled.as_ref().is_some_and(|d| d.chat == chat))
                .map(|s| s.rect)
                .expect("a chat section")
        };
        (of(1), of(3))
    });
    assert!(second.y > first.y + first.h, "chat 2 stands below chat 1");
    // The tab's text: 30 canvas px in from the section's corner, half a tab above it.
    let grab = screen(&wb, cx, (second.x + 30., second.y - 16.));
    drag(cx, grab, point(px(40.), px(30.)));
    let saved = stored(&sent(&wb, cx));
    assert_eq!(saved.len(), 1, "one save");
    let moved = (saved[0].iter())
        .find(|s| s.root == 3)
        .expect("chat 2 saved");
    assert_eq!(
        (moved.x, moved.y),
        (f64::from(second.x) + 100., f64::from(second.y) + 75.),
        "40 x 30 screen px at 40%"
    );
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

/// A fit lands on any zoom (45.2 %) and the canvas is drawn at the nearest whole percent (45 %): a
/// held gutter still moves exactly as far as the pointer, so the next press where it was let go
/// grabs it.
#[gpui::test]
fn a_dragged_gutter_stays_under_the_pointer_between_zoom_steps(cx: &mut TestAppContext) {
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
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera.zoom = 0.452;
        t.camera.pan = point(0., 0.);
    });
    let from = bounds(cx, "gutter-0").center();
    let width = rect_of(&wb, cx, 1).w;
    let by = point(px(-27.), px(0.));
    drag(cx, from, by);
    let to = bounds(cx, "gutter-0").center();
    assert!(
        f32::from(to.x - (from.x + by.x)).abs() < 0.1,
        "pressed at {from:?}, let go at {:?}, drawn at {to:?}",
        from + by
    );
    // 27 px at the drawn 45 %: 60 canvas px.
    assert!((rect_of(&wb, cx, 1).w - (width - 60.)).abs() < 0.1);
    assert_eq!(
        wb.read_with(cx, |t, _| t.camera.zoom),
        0.452,
        "the exact zoom is kept"
    );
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
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert!(cx.debug_bounds("section-rename").is_some(), "in the tab");
    assert!(
        cx.debug_bounds("rename-1").is_none(),
        "not in the chat's window"
    );
    cx.simulate_input("Shared name");
    cx.simulate_keystrokes("enter");
    let calls = sent(&wb, cx);
    assert!(
        calls.iter().any(|c| matches!(c, Call::ChatUpdate { node_id: 1, title: Some(t), .. } if t == "Shared name")),
        "{calls:?}"
    );
}

/// `5654f539`: the field starts where the name did and grows with what is typed, up to the width
/// the section leaves it; the dot and the text stay where they were.
#[gpui::test]
fn a_section_name_is_edited_inside_its_tab(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    let title = bounds(cx, "section-title");
    double_click(cx, title.center());
    let field = |cx: &mut VisualTestContext| {
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        cx.debug_bounds("section-rename").expect("the field")
    };
    let (z, w) = wb.read_with(cx, |t, _| (t.camera.zoom, t.scene.sections[0].rect.w));
    let short = field(cx);
    // The dot is 8 px, 7 px before the text.
    let text = title.left() + px(15. * z);
    assert!((short.left() - text).abs() < px(1.), "{short:?} {text:?}");
    cx.simulate_input("A name with quite a few more letters");
    let long = field(cx);
    assert_eq!(bounds(cx, "section-title").left(), title.left(), "the dot");
    assert_eq!(long.left(), short.left(), "and the text stay");
    assert!(long.size.width > short.size.width, "it grew");
    cx.simulate_input(&" and more".repeat(20));
    // Drawn on whole screen px, so it may be one of them wider.
    let most = f32::from(field(cx).size.width) + 12. * z;
    assert!(most <= (w - 160.).min(320.) * z + 1., "{most} in {w}");
}

/// `open_small` with branches `ids` (each a second answer to the chat's first message), and the
/// camera back at 40% after they refit it, the heads clear of the crumb above them.
fn with_branches(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    ids: &[clerse_protocol::NodeId],
) {
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        for &id in ids {
            l.model.apply(Event::NodeCreated {
                node: node(id, Some(1), Role::User),
            });
        }
        l.dirty = true;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera.zoom = 0.4;
        t.camera.pan = point(0., 100.);
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
}

/// The screen point of canvas point `(x, y)`.
fn screen(wb: &Entity<Workbench>, cx: &mut VisualTestContext, (x, y): (f32, f32)) -> Point<Pixels> {
    wb.read_with(cx, |t, _| {
        let c = t.camera;
        point(px(c.pan.x + x * c.zoom), px(c.pan.y + y * c.zoom))
    })
}

/// C32: the dash folds the section to a 56 px strip with no tiles; stored with the layout in one
/// undo step; `u` unfolds it.
#[gpui::test]
fn the_dash_folds_the_section_to_its_tab_and_u_unfolds_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    let before = frame(&wb, cx);
    let dash = bounds(cx, "section-fold").center();
    drag(cx, dash, point(px(0.), px(0.)));
    let saved = stored(&sent(&wb, cx));
    assert_eq!(saved.len(), 1);
    assert!(saved[0][0].folded, "stored folded");
    assert_eq!(
        saved[0][0].h,
        f64::from(before.h),
        "it keeps the height it unfolds to"
    );
    let now = frame(&wb, cx);
    assert_eq!(
        (now.x, now.y, now.w, now.h),
        (before.x, before.y, before.w, 56.)
    );
    wb.read_with(cx, |t, _| {
        assert!(t.scene.windows.iter().all(|w| w.id != 1), "the chat hides");
        assert_eq!(
            t.live_ref().unwrap().model.status,
            "Section folded to its tab: the dash unfolds it"
        );
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    wb.read_with(cx, |t, _| {
        let s = t.scene.sections.iter().find(|s| s.tiled.is_some()).unwrap();
        assert!(
            s.tiled.as_ref().unwrap().folded,
            "drawn folded: no edges or gutters"
        );
    });
    let undo = wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.dirty = true;
        l.model.undo()
    });
    assert!(!stored(&undo)[0][0].folded);
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert_eq!(frame(&wb, cx), before);
    wb.read_with(cx, |t, _| {
        assert_eq!(t.live_ref().unwrap().model.status, "undid fold the section")
    });
}

/// C34: a branch tile dragged by its head past 6 px shows the landing box; dropped on the
/// chat's left half it lands first beside the chat, in one save and the undo step "move a tile".
#[gpui::test]
fn a_tile_dragged_onto_the_chat_lands_first_beside_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    with_branches(&wb, cx, &[3, 4]);
    let (b3, b4) = (rect_of(&wb, cx, 3), rect_of(&wb, cx, 4));
    assert!(b3.x < b4.x, "3 then 4");
    let chat = rect_of(&wb, cx, 1);
    let m = Modifiers::default();
    let grab = head_of(cx, 4).center();
    let to = screen(&wb, cx, (chat.x + 30., chat.y + chat.h / 2.));
    cx.simulate_mouse_move(grab, None, m);
    cx.simulate_mouse_down(grab, MouseButton::Left, m);
    cx.simulate_mouse_move(grab + point(px(2.), px(0.)), Some(MouseButton::Left), m);
    cx.run_until_parked();
    wb.read_with(cx, |t, _| {
        assert!(
            t.live_ref().unwrap().ui.section_drop.is_none(),
            "under 6 px: no drag"
        )
    });
    cx.simulate_mouse_move(to, Some(MouseButton::Left), m);
    cx.run_until_parked();
    let mark = bounds(cx, "landing-box");
    // The box is where tile 4 lands: where tile 3 stands now (first beside the chat).
    let want = screen(&wb, cx, (b3.x, b3.y));
    assert!(
        (mark.origin.x - want.x).abs() < px(1.) && (mark.origin.y - want.y).abs() < px(1.),
        "{mark:?} vs {want:?}"
    );
    assert!(
        stored(&sent(&wb, cx)).is_empty(),
        "nothing saved while held"
    );
    cx.simulate_mouse_up(to, MouseButton::Left, m);
    cx.run_until_parked();
    let saved = stored(&sent(&wb, cx));
    assert_eq!(saved.len(), 1);
    let leaves: Vec<_> = saved[0][0]
        .tree
        .as_ref()
        .unwrap()
        .leaves()
        .into_iter()
        .copied()
        .collect();
    use clerse_protocol::SectionTile::Branch;
    assert_eq!(leaves, [Branch(4), Branch(3)]);
    assert!(rect_of(&wb, cx, 4).x < rect_of(&wb, cx, 3).x);
    wb.read_with(cx, |t, _| {
        assert!(
            t.live_ref().unwrap().ui.section_drop.is_none(),
            "the box goes on the release"
        );
        assert!(
            t.scene
                .sections
                .iter()
                .all(|s| s.tiled.as_ref().is_none_or(|t| t.mark.is_none()))
        );
    });
    let status = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
    assert!(status.ends_with("moved (u undoes)"), "{status}");
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.dirty = true;
        l.model.undo();
        assert_eq!(l.model.status, "undid move a tile");
    });
}

/// C35: the chat's tab dragged past the section's middle dims the chat and shows its box at the
/// other end; the release flips the section, one save, undo "move the chat".
#[gpui::test]
fn the_chat_tab_dragged_past_the_middle_moves_the_chat_to_the_other_end(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    with_branches(&wb, cx, &[3]);
    let (chat, branch) = (rect_of(&wb, cx, 1), rect_of(&wb, cx, 3));
    let f = frame(&wb, cx);
    let m = Modifiers::default();
    let tab = bounds(cx, "win-tab-frame-1").center();
    let to = screen(&wb, cx, (f.x + f.w - 40., f.y + f.h / 2.));
    cx.simulate_mouse_move(tab, None, m);
    cx.simulate_mouse_down(tab, MouseButton::Left, m);
    cx.simulate_mouse_move(to, Some(MouseButton::Left), m);
    cx.run_until_parked();
    wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == 1).unwrap();
        assert!(w.dimmed, "the chat dims while its box shows");
    });
    let mark = bounds(cx, "landing-box");
    let want = screen(&wb, cx, (f.x + f.w - section::PAD as f32 - chat.w, chat.y));
    assert!(
        (mark.origin.x - want.x).abs() < px(1.),
        "{mark:?} vs {want:?}"
    );
    cx.simulate_mouse_up(to, MouseButton::Left, m);
    cx.run_until_parked();
    let saved = stored(&sent(&wb, cx));
    assert_eq!(saved.len(), 1);
    assert!(saved[0][0].flipped);
    let (c2, b2) = (rect_of(&wb, cx, 1), rect_of(&wb, cx, 3));
    assert_eq!(
        (b2.x, c2.x + c2.w),
        (chat.x, branch.x + branch.w),
        "the chat is right"
    );
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        assert!(
            l.model.status.contains("to the right"),
            "{}",
            l.model.status
        );
        l.dirty = true;
        l.model.undo();
        assert_eq!(l.model.status, "undid move the chat");
    });
}

/// V12: the Views window's tab dragged past 6 px dims the window, shows the blob and the landing
/// box; dropped on the chat's left half it lands first beside the chat, one save, undo "move a
/// tile". A press that does not move changes nothing.
#[gpui::test]
fn the_views_tab_dragged_onto_the_chat_lands_first_beside_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_views(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    with_branches(&wb, cx, &[3]);
    sent(&wb, cx);
    let chat = rect_of(&wb, cx, 1);
    let views = |t: &Workbench| {
        let s = t.scene.sections.iter().find_map(|s| s.tiled.as_ref());
        s.and_then(|s| s.views.clone()).expect("a Views window")
    };
    let m = Modifiers::default();
    let grab = bounds(cx, "views-win-tab").center();
    let to = screen(&wb, cx, (chat.x + 30., chat.y + chat.h / 2.));
    cx.simulate_mouse_move(grab, None, m);
    cx.simulate_mouse_down(grab, MouseButton::Left, m);
    cx.simulate_mouse_up(grab, MouseButton::Left, m);
    cx.run_until_parked();
    assert!(
        stored(&sent(&wb, cx)).is_empty(),
        "a plain press saves nothing"
    );
    cx.simulate_mouse_down(grab, MouseButton::Left, m);
    cx.simulate_mouse_move(grab + point(px(2.), px(0.)), Some(MouseButton::Left), m);
    cx.run_until_parked();
    wb.read_with(cx, |t, _| {
        assert!(t.views_ghost().is_none(), "under 6 px: no drag");
    });
    cx.simulate_mouse_move(to, Some(MouseButton::Left), m);
    cx.run_until_parked();
    bounds(cx, "landing-box");
    wb.read_with(cx, |t, _| {
        assert!(views(t).held, "the window dims while its box shows");
        assert!(t.views_ghost().is_some(), "the blob follows the pointer");
    });
    assert!(
        stored(&sent(&wb, cx)).is_empty(),
        "nothing saved while held"
    );
    cx.simulate_mouse_up(to, MouseButton::Left, m);
    cx.run_until_parked();
    let saved = stored(&sent(&wb, cx));
    assert_eq!(saved.len(), 1);
    let leaves: Vec<_> = saved[0][0]
        .tree
        .as_ref()
        .unwrap()
        .leaves()
        .into_iter()
        .copied()
        .collect();
    use clerse_protocol::SectionTile::{Branch, Views};
    assert_eq!(leaves, [Views, Branch(3)]);
    wb.read_with(cx, |t, _| {
        assert!(!views(t).held && t.views_ghost().is_none(), "the hold ends");
        let l = t.live_ref().unwrap();
        assert!(l.ui.section_drop.is_none());
        assert_eq!(l.model.status, "Views window moved (u undoes)");
        let m = &l.model;
        let next = m.undo.next(m.surface().unwrap(), true);
        assert_eq!(next.map(|e| e.label.as_str()), Some("move a tile"));
    });
}

/// With its section folded, a branch tile is not on screen: `p` must neither dock it nor park it.
#[gpui::test]
fn p_on_a_branch_of_a_folded_section_does_nothing(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    with_branches(&wb, cx, &[3]);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.select(Some(3));
        l.dirty = true;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let dash = bounds(cx, "section-fold").center();
    drag(cx, dash, point(px(0.), px(0.)));
    sent(&wb, cx);
    cx.simulate_keystrokes("p");
    cx.run_until_parked();
    let calls = sent(&wb, cx);
    assert!(calls.is_empty(), "{calls:?}");
    wb.read_with(cx, |t, _| {
        assert!(t.live_ref().unwrap().ui.parked.is_empty());
    });
}

/// C15, C8: a new chat's section is stored 120 under the others, and the camera shows it without
/// changing a zoom of 0.7 or more.
#[gpui::test]
fn a_new_chat_is_placed_under_the_others_once_and_shown_at_the_held_zoom(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    let first = frame(&wb, cx);
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera.zoom = 0.8;
    });
    sent(&wb, cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.apply(Event::NodeCreated {
            node: node(10, None, Role::User),
        });
        l.model.select(Some(10));
        l.dirty = true;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let calls = sent(&wb, cx);
    let saved = stored(&calls);
    let new = saved.iter().flatten().find(|s| s.root == 10);
    let new = new.expect("the new chat's place is stored");
    assert_eq!(
        (new.x as f32, new.y as f32),
        (first.x, first.y + first.h + 120.)
    );
    assert_eq!(wb.read_with(cx, |t, _| t.target_camera().zoom), 0.8);
}

/// C8: the only chat closed (over the socket: the UI keeps two open) and opened again. The "New
/// chat" window shown meanwhile is no chat, so no place is stored for it; the chat that comes back
/// is shown whole (its section fitted, as the page's `reopenChat` does), wherever the camera was.
#[gpui::test]
fn the_only_chat_closed_and_reopened_stores_no_place_and_is_shown(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    let chat = frame(&wb, cx);
    let set_canvas = |cx: &mut VisualTestContext, off: bool| {
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            let mut root = node(1, None, Role::User);
            root.content.off_canvas = off;
            l.model.apply(Event::NodeUpdated { node: root });
            l.dirty = true;
        });
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
    };
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.select(Some(2));
        // The chat's place is stored (arranged once), so a new section would be placed below it.
        let placed = l.sections[0].layout.clone();
        l.model.layout.as_mut().unwrap().sections = vec![placed];
    });
    set_canvas(cx, true);
    let calls = sent(&wb, cx);
    assert!(
        stored(&calls).iter().flatten().all(|s| s.root != NO_CHAT),
        "a place was stored for the New chat window: {calls:?}"
    );
    // Somewhere else, under the zoom a reopen keeps.
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera.zoom = 0.5;
        t.camera.pan = point(-3000., -3000.);
    });
    set_canvas(cx, false);
    let (got, want) = wb.read_with(cx, |t, _| {
        use crate::canvas::camera;
        let vp = t.last_canvas.unwrap();
        (
            t.target_camera(),
            camera::cam_fit(camera::chat_fit_box(chat), vp),
        )
    });
    let ((x, y), zoom) = want;
    assert!(
        (got.pan.x - x).abs() < 0.01
            && (got.pan.y - y).abs() < 0.01
            && (got.zoom - zoom).abs() < 1e-4,
        "the reopened chat's section is fitted: {got:?} vs {want:?}"
    );
}

/// A live, empty workspace with its saved canvas loaded: only the "New chat" window.
fn open_new_chat(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_small(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.nodes.clear();
        l.model.selected = None;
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
    sent(&wb, cx);
    (wb, cx)
}

/// The "New chat" window moves by its head, resizes by its section's edge and folds by its `-`,
/// like any chat (UX page). No node exists to store it under, so nothing is sent; the first
/// chat takes the box over.
#[gpui::test]
fn the_new_chat_window_moves_resizes_folds_and_hands_its_box_to_the_first_chat(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = open_new_chat(cx);
    let start = frame(&wb, cx);
    let head = head_of(cx, EMPTY_WIN).origin + point(px(20.), px(8.));
    drag(cx, head, point(px(40.), px(20.)));
    let moved = frame(&wb, cx);
    assert_eq!((moved.x - start.x, moved.y - start.y), (100., 50.));
    let edge = bounds(cx, "section-Right").center();
    drag(cx, edge, point(px(20.), px(0.)));
    let wide = frame(&wb, cx);
    // A drag stores whole pixels.
    assert_eq!((wide.w, wide.h), (moved.w + 50., moved.h.floor()));
    let fold = bounds(cx, "win-min-frame-0").center();
    drag(cx, fold, point(px(0.), px(0.)));
    assert_eq!(frame(&wb, cx).h, 56., "folded to its tab");
    let dash = bounds(cx, "section-fold").center();
    drag(cx, dash, point(px(0.), px(0.)));
    assert_eq!(frame(&wb, cx), wide, "unfolded where it was");
    let calls = sent(&wb, cx);
    assert!(stored(&calls).is_empty(), "nothing to store: {calls:?}");

    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.apply(Event::NodeCreated {
            node: node(1, None, Role::User),
        });
        l.dirty = true;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert_eq!(frame(&wb, cx), wide, "the chat stands where New chat did");
    let saved = stored(&sent(&wb, cx));
    assert_eq!(saved.last().map(|s| s[0].root), Some(1));
}
