use super::remote::{CODEX, account_of};
use super::windows::head_of;
use super::*;
use crate::canvas::section::{self, GAP};
use crate::derive::{EMPTY_WIN, NO_CHAT};
use clerse_protocol::{CanvasLayout, SectionLayout};

pub(super) fn open_small(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.ui.new_chat_size = Some((400., 300.));
        l.model.layout = Some(CanvasLayout::default());
        l.dirty = true;
    });
    draw(cx);
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera_auto = false;
        t.camera.zoom = 0.4;
        t.camera.pan = point(0., 0.);
    });
    draw(cx);
    sent(&wb, cx);
    (wb, cx)
}

fn frame(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> crate::canvas::scene::Rect {
    let s = laid(wb, cx, 0);
    crate::canvas::scene::Rect {
        x: s.x as f32,
        y: s.y as f32,
        w: s.w as f32,
        h: s.h as f32,
    }
}

fn laid(wb: &Entity<Workbench>, cx: &mut VisualTestContext, i: usize) -> SectionLayout {
    wb.read_with(cx, |t, _| t.live_ref().unwrap().sections[i].layout.clone())
}

fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> gpui::Bounds<Pixels> {
    draw(cx);
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"))
}

#[gpui::test]
fn a_new_branch_joins_the_section_and_the_camera_fits_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    let before = frame(&wb, cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        branch_3_made(&mut l.model);
        l.dirty = true;
    });
    draw(cx);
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
    assert_eq!(sections_saved(&sent(&wb, cx)), [[laid(&wb, cx, 0)]]);
    let undo = wb.update(cx, |t, _| t.live_mut().unwrap().model.undo());
    let whole = [Call::NodeDelete { node_id: 3 }];
    assert_eq!(undo, whole, "the step is the branch, its tile is none");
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

#[gpui::test]
fn a_views_window_that_comes_and_goes_moves_only_the_right_side_of_the_section(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = open_small(cx);
    tool_ran(&wb, cx, "a", "Read", json!({"file_path": "/w/a.rs"}));
    let mut view = a_view(1, tool_item(&wb, cx, 0));
    let seen = |cx: &mut VisualTestContext| {
        draw(cx);
        let line = wb.read_with(cx, |t, _| t.scene.sections[0].rect);
        (line, rect_of(&wb, cx, 1))
    };
    let alone = seen(cx);
    let (line, chat) = alone;
    assert_eq!((chat.x - line.x, chat.y - line.y), (14., 12.));
    assert_eq!((line.w - chat.w, line.h - chat.h), (28., 26.));

    view_answer(&wb, cx, view.clone());
    let (wide, beside) = seen(cx);
    assert!(wide.w >= line.w + GAP as f32 + section::VIEWS_MIN_W as f32);
    assert_eq!((wide.x, wide.y, wide.h), (line.x, line.y, line.h));
    assert_eq!(beside, chat);

    view.state = clerse_protocol::ViewState::Closed;
    view_answer(&wb, cx, view);
    assert_eq!(seen(cx), alone);
}

#[gpui::test]
fn a_dragged_chat_is_moved_and_no_window_is_drawn_again(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    let (m, left) = (Modifiers::default(), MouseButton::Left);
    let title = bounds(cx, "section-title").center();
    cx.simulate_mouse_move(title, None, m);
    cx.simulate_mouse_down(title, left, m);
    cx.simulate_mouse_move(title + point(px(-40.), px(30.)), left, m);
    let state = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        let drawn = cx.update(|w, _| w.draw_counters());
        (rect_of(wb, cx, 1), drawn.draws, drawn.views)
    };
    let (rect, draws, views) = state(&wb, cx);
    cx.simulate_mouse_move(title + point(px(-80.), px(60.)), left, m);
    let after = state(&wb, cx);
    assert_eq!((after.0.x - rect.x, after.0.y - rect.y), (-100., 75.));
    assert!(after.1 > draws, "the canvas is drawn");
    assert_eq!(after.2, views, "its windows are not");
}

#[gpui::test]
fn a_drag_goes_on_over_every_bar(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    let m = Modifiers::default();
    let over = ["crumb-thread", "bar-ZoomIn", "rail-Keys", "minimap-open"].map(|bar| {
        let at = cx.debug_bounds(bar);
        (bar, at.unwrap_or_else(|| panic!("{bar} is drawn")).center())
    });
    let near = |a: f32, b: f32| (a - b).abs() < 0.1;

    let title = bounds(cx, "section-title").center();
    cx.simulate_mouse_move(title, None, m);
    cx.simulate_mouse_down(title, MouseButton::Left, m);
    let from = title + point(px(40.), px(30.));
    cx.simulate_mouse_move(from, MouseButton::Left, m);
    let start = rect_of(&wb, cx, 1);
    for (bar, at) in over {
        cx.simulate_mouse_move(at, MouseButton::Left, m);
        let (now, by) = (rect_of(&wb, cx, 1), at - from);
        assert!(
            near(now.x - start.x, f32::from(by.x) * 2.5)
                && near(now.y - start.y, f32::from(by.y) * 2.5),
            "over {bar}: {start:?} {now:?}, moved by {by:?}"
        );
    }
    cx.simulate_mouse_move(from, MouseButton::Left, m);
    cx.simulate_mouse_up(from, MouseButton::Left, m);

    let empty = point(px(1200.), px(700.));
    cx.simulate_mouse_move(empty, None, m);
    cx.simulate_mouse_down(empty, MouseButton::Middle, m);
    let start = wb.read_with(cx, |t, _| t.camera.pan);
    for (bar, at) in over {
        cx.simulate_mouse_move(at, MouseButton::Middle, m);
        let (now, by) = (wb.read_with(cx, |t, _| t.camera.pan), at - empty);
        assert!(
            near(now.x - start.x, by.x.into()) && near(now.y - start.y, by.y.into()),
            "over {bar}: {start:?} {now:?}, moved by {by:?}"
        );
    }
}

#[gpui::test]
fn the_camera_does_not_follow_a_chat_that_was_let_go(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    wb.update(cx, |t, _| t.camera.pan = point(200., 200.));
    let title = bounds(cx, "section-title").center();
    let chat = rect_of(&wb, cx, 1);
    let pan = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.target_camera().pan);
    let before = pan(cx);
    wb.update_in(cx, |t, w, cx| {
        let id = t.live_ref().unwrap().sections[0].id;
        let down = MouseDownEvent {
            button: MouseButton::Left,
            position: title,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        };
        t.section_event(
            id,
            clerse_theme::components::SectionHit::Title,
            &down,
            w,
            cx,
        );
        t.hold_moved(title + point(px(0.), px(500.)), w, cx);
        t.end_hold();
        cx.notify();
    });
    draw(cx);
    assert_eq!(rect_of(&wb, cx, 1).y - chat.y, 1250.);
    assert_eq!(pan(cx), before);
}

#[gpui::test]
fn a_title_drag_moves_the_section_in_one_save_and_undo_step(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    let before = frame(&wb, cx);
    let chat = rect_of(&wb, cx, 1);
    let title = bounds(cx, "section-title").center();
    drag_by(cx, title, point(px(40.), px(30.)));
    let calls = sent(&wb, cx);
    let saved = sections_saved(&calls);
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
    let back = &sections_saved(&undo)[0][0];
    assert_eq!(
        (back.x, back.y),
        (f64::from(before.x), f64::from(before.y)),
        "back where it was drawn"
    );
    draw(cx);
    assert_eq!(frame(&wb, cx), before);
}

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
    draw(cx);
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
    let was = laid(&wb, cx, 1);
    let grab = screen(&wb, cx, (second.x + 30., second.y - 16.));
    drag_by(cx, grab, point(px(40.), px(30.)));
    let saved = sections_saved(&sent(&wb, cx));
    assert_eq!(saved.len(), 1, "one save");
    let moved = (saved[0].iter())
        .find(|s| s.root == 3)
        .expect("chat 2 saved");
    assert_eq!(
        (moved.x, moved.y),
        (was.x + 100., was.y + 75.),
        "40 x 30 screen px at 40%"
    );
}

#[gpui::test]
fn the_right_edge_widens_the_section(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    let before = frame(&wb, cx);
    let edge = bounds(cx, "section-Right").center();
    drag_by(cx, edge, point(px(20.), px(0.)));
    let saved = sections_saved(&sent(&wb, cx));
    let s = &saved[0][0];
    assert_eq!((s.w, s.h), (f64::from(before.w) + 50., f64::from(before.h)));
    assert_eq!(
        s.chat_w,
        s.w - 2. * section::PAD,
        "alone, the chat fills it"
    );
}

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
    draw(cx);
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera.zoom = 0.4;
        t.camera.pan = point(0., 0.);
    });
    let (chat, branch) = (rect_of(&wb, cx, 1), rect_of(&wb, cx, 3));
    sent(&wb, cx);
    let gutter = bounds(cx, "gutter-0").center();
    drag_by(cx, gutter, point(px(-8.), px(0.)));
    let (c2, b2) = (rect_of(&wb, cx, 1), rect_of(&wb, cx, 3));
    assert_eq!((c2.w, b2.w), (chat.w - 20., branch.w + 20.));
    assert_eq!(
        b2.x + b2.w,
        branch.x + branch.w,
        "the section keeps its width"
    );
    assert_eq!(sections_saved(&sent(&wb, cx)).len(), 1);
    let at = bounds(cx, "gutter-0").center();
    double_click(cx, at);
    cx.run_until_parked();
    assert_eq!((rect_of(&wb, cx, 1), rect_of(&wb, cx, 3)), (chat, branch));
}

#[gpui::test]
fn a_double_click_on_a_hub_row_does_nothing_to_the_canvas_it_opens(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    incoming(
        &wb,
        cx,
        Incoming::msg(ServerMsg::event(Event::NodeCreated {
            node: node(3, Some(1), Role::User),
        })),
    );
    draw(cx);
    wb.update(cx, |t, _| t.glide = None);
    draw(cx);
    sent(&wb, cx);
    let gutter = bounds(cx, "gutter-0").center();
    drag_by(cx, gutter, point(px(-30.), px(0.)));
    draw(cx);
    let (arranged, gutter) = (laid(&wb, cx, 0), bounds(cx, "gutter-0").center());
    assert_eq!(sections_saved(&sent(&wb, cx)).len(), 1);

    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.view = View::Menu;
        l.dirty = true;
    });
    draw(cx);
    draw(cx);
    let row = cx.debug_bounds("ws-row-0").expect("the row").center();
    wb.update(cx, |t, _| t.camera.pan += (row - gutter).map(f32::from));
    let press = |cx: &mut VisualTestContext, click_count| {
        let (button, modifiers) = (MouseButton::Left, Modifiers::default());
        cx.simulate_event(gpui::MouseDownEvent {
            button,
            position: row,
            modifiers,
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(gpui::MouseUpEvent {
            button,
            position: row,
            modifiers,
            click_count,
        });
        cx.run_until_parked();
    };
    cx.simulate_mouse_move(row, None, Modifiers::default());
    press(cx, 1);
    if wb.read_with(cx, |t, _| t.view()) == View::Menu {
        press(cx, 1);
    }
    assert_eq!(wb.read_with(cx, |t, _| t.view()), View::Canvas);
    draw(cx);
    wb.update(cx, |t, _| t.glide = None);
    draw(cx);
    let under = bounds(cx, "gutter-0");
    let by = row - under.center();
    wb.update(cx, |t, _| t.camera.pan += by.map(f32::from));
    draw(cx);
    assert!(bounds(cx, "gutter-0").contains(&row));
    press(cx, 2);
    draw(cx);
    assert_eq!(laid(&wb, cx, 0), arranged);
    assert_eq!(
        sections_saved(&sent(&wb, cx)),
        Vec::<Vec<SectionLayout>>::new()
    );
    double_click(cx, row);
    assert_ne!(laid(&wb, cx, 0), arranged);
}

#[gpui::test]
fn a_press_on_a_section_selects_its_chat(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    for n in [node(3, Some(1), Role::User), node(4, None, Role::User)] {
        incoming(
            &wb,
            cx,
            Incoming::msg(ServerMsg::event(Event::NodeCreated { node: n })),
        );
    }
    let select = |cx: &mut VisualTestContext, n| {
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            l.model.select(Some(n));
            l.dirty = true;
        });
        draw(cx);
        wb.update(cx, |t, _| {
            t.glide = None;
            t.section_fit = None;
            t.camera.zoom = 0.4;
            t.camera.pan = point(0., 0.);
        });
        draw(cx);
    };
    let selected = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.scene.selected);
    select(cx, 4);
    assert_eq!(selected(cx), Some(4));
    let at = bounds(cx, "gutter-0").center();
    click(cx, at);
    draw(cx);
    assert_eq!(selected(cx), Some(1), "the gutter's chat");
    let pan = wb.read_with(cx, |t, _| t.target_camera().pan);
    assert_eq!(pan, point(0., 0.), "the camera stays");
    select(cx, 3);
    let at = bounds(cx, "gutter-0").center();
    click(cx, at);
    draw(cx);
    assert_eq!(selected(cx), Some(3), "its branch keeps the selection");
}

#[gpui::test]
fn a_drag_begun_before_the_stored_canvas_came_is_not_saved_over_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    let mut there = laid(&wb, cx, 0);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.layout = None;
        l.dirty = true;
    });
    draw(cx);
    let (at, m) = (bounds(cx, "section-title").center(), Modifiers::default());
    cx.simulate_mouse_down(at, MouseButton::Left, m);
    cx.simulate_mouse_move(at + point(px(40.), px(0.)), MouseButton::Left, m);
    (there.x, there.w) = (there.x + 900., there.w + 100.);
    let canvas = CanvasLayout {
        sections: vec![there.clone()],
        ..Default::default()
    };
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let get = Call::CanvasGet { project_id: 1 };
            l.model.on_response(&get, Ok(json!(canvas)));
            l.dirty = true;
        });
    });
    draw(cx);
    cx.simulate_mouse_move(at + point(px(80.), px(0.)), MouseButton::Left, m);
    cx.simulate_mouse_up(at + point(px(80.), px(0.)), MouseButton::Left, m);
    draw(cx);
    assert_eq!(
        sections_saved(&sent(&wb, cx)),
        Vec::<Vec<SectionLayout>>::new()
    );
    assert_eq!(laid(&wb, cx, 0).x, there.x);
}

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
    draw(cx);
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera.zoom = 0.452;
        t.camera.pan = point(0., 0.);
    });
    let from = bounds(cx, "gutter-0").center();
    let width = rect_of(&wb, cx, 1).w;
    let by = point(px(-27.), px(0.));
    drag_by(cx, from, by);
    let to = bounds(cx, "gutter-0").center();
    assert!(
        f32::from(to.x - (from.x + by.x)).abs() < 0.1,
        "pressed at {from:?}, let go at {:?}, drawn at {to:?}",
        from + by
    );
    assert!((rect_of(&wb, cx, 1).w - (width - 60.)).abs() < 0.1);
    assert_eq!(
        wb.read_with(cx, |t, _| t.camera.zoom),
        0.452,
        "the exact zoom is kept"
    );
}

#[gpui::test]
fn the_section_tab_renames_the_chat(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    let title = bounds(cx, "section-title").center();
    double_click(cx, title);
    assert!(
        wb.read_with(cx, |t, _| t.renaming.is_some()),
        "the field opens"
    );
    draw(cx);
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

#[gpui::test]
fn a_section_name_is_edited_inside_its_tab(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    let title = bounds(cx, "section-title");
    double_click(cx, title.center());
    let field = |cx: &mut VisualTestContext| {
        draw(cx);
        cx.debug_bounds("section-rename").expect("the field")
    };
    let (z, w) = wb.read_with(cx, |t, _| (t.camera.zoom, t.scene.sections[0].rect.w));
    let short = field(cx);
    let text = title.left() + px(15. * z);
    assert!((short.left() - text).abs() < px(1.), "{short:?} {text:?}");
    cx.simulate_input("A name with quite a few more letters");
    let long = field(cx);
    assert_eq!(bounds(cx, "section-title").left(), title.left(), "the dot");
    assert_eq!(long.left(), short.left(), "and the text stay");
    assert!(long.size.width > short.size.width, "it grew");
    paste(cx, &" and more".repeat(19));
    cx.simulate_input(" and more");
    let most = f32::from(field(cx).size.width) + 12. * z;
    assert!(most <= (w - 160.).min(320.) * z + 1., "{most} in {w}");
}

pub(super) fn with_branches(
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
    draw(cx);
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera.zoom = 0.4;
        t.camera.pan = point(0., 100.);
    });
    draw(cx);
    sent(wb, cx);
}

pub(super) fn screen(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    (x, y): (f32, f32),
) -> Point<Pixels> {
    wb.read_with(cx, |t, _| {
        let c = t.camera;
        point(px(c.pan.x + x * c.zoom), px(c.pan.y + y * c.zoom))
    })
}

pub(super) fn settle(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    for _ in 0..3 {
        wb.update(cx, |t, cx| {
            t.frozen_ms = Some(t.now_ms() + 400.);
            cx.notify();
        });
        draw(cx);
    }
}

#[gpui::test]
fn a_kept_section_looks_like_one_drawn_anew(cx: &mut TestAppContext) {
    clerse_theme::motion::desktop_asks(true);
    let (wb, cx) = open_small(cx);
    with_branches(&wb, cx, &[3, 5]);
    settle(&wb, cx);
    type Step = fn(&mut Workbench, &mut gpui::Context<Workbench>);
    let steps: [(&str, Step); 9] = [
        ("moved", |t, cx| t.pan_by(31., -12., cx)),
        ("moved by parts of a pixel", |t, cx| t.pan_by(7.3, 4.6, cx)),
        ("zoomed", |t, cx| t.set_zoom(0.53, point(300., 200.), cx)),
        ("its title half out of view", |t, cx| {
            t.pan_by(0., -t.camera.pan.y - 6., cx);
        }),
        ("back", |t, cx| t.pan_by(0., 90., cx)),
        ("renamed", |t, _| {
            let nodes = &mut t.live_mut().unwrap().model.nodes;
            nodes.iter_mut().find(|n| n.id == 1).unwrap().content.title = Some("Other".into());
        }),
        ("working", |t, _| {
            let nodes = &mut t.live_mut().unwrap().model.nodes;
            nodes.iter_mut().find(|n| n.id == 2).unwrap().status =
                clerse_protocol::NodeStatus::Streaming;
        }),
        ("smaller", |t, _| {
            t.live_mut().unwrap().ui.new_chat_size = Some((380., 260.));
        }),
        ("moved again", |t, cx| t.pan_by(-20., 11., cx)),
    ];
    let mut looks = vec![];
    for (step, change) in steps {
        wb.update(cx, |t, cx| {
            change(t, cx);
            t.live_mut().unwrap().dirty = true;
            cx.notify();
        });
        cx.run_until_parked();
        advance_chats(cx, 0.5);
        wb.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        let kept = cx.scene();
        draw(cx);
        assert_eq!(kept, cx.scene(), "{step}");
        looks.push(kept);
    }
    looks.dedup();
    assert!(looks.len() >= 8, "{} looks of 9 steps", looks.len());
}

#[gpui::test]
fn the_section_has_no_fold_button(cx: &mut TestAppContext) {
    let (_wb, cx) = open_small(cx);
    bounds(cx, "section-Right");
    assert!(cx.debug_bounds("section-fold").is_none());
}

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
    wb.read_with(cx, |t, _| assert!(!t.in_hand(), "under 5 px: no drag"));
    cx.simulate_mouse_move(to, Some(MouseButton::Left), m);
    settle(&wb, cx);
    bounds(cx, "in-hand");
    let mark = bounds(cx, "landing-box");
    let want = screen(&wb, cx, (b3.x, b3.y));
    assert!(
        (mark.origin.x - want.x).abs() < px(1.) && (mark.origin.y - want.y).abs() < px(1.),
        "{mark:?} vs {want:?}"
    );
    assert!(
        sections_saved(&sent(&wb, cx)).is_empty(),
        "nothing saved while held"
    );
    cx.simulate_mouse_up(to, MouseButton::Left, m);
    cx.run_until_parked();
    let saved = sections_saved(&sent(&wb, cx));
    assert_eq!(saved.len(), 1);
    let leaves = saved[0][0].tree.as_ref().unwrap().leaves();
    use clerse_protocol::SectionTile::Branch;
    assert_eq!(leaves, [&Branch(4), &Branch(3)]);
    assert!(rect_of(&wb, cx, 4).x < rect_of(&wb, cx, 3).x);
    settle(&wb, cx);
    wb.read_with(cx, |t, _| {
        assert!(t.carrying.is_none(), "it stands in its place");
        assert!(t.box_fade.is_none(), "the box is gone");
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

fn look_of(cx: &mut VisualTestContext, window: &'static str) -> Vec<String> {
    let scale = cx.update(|w, _| w.scale_factor());
    let at = cx.debug_bounds(window).expect("drawn").dilate(px(1.));
    let at = at.map(|v| v * scale);
    let within = |line: &str| {
        let (corner, size) = line.split_once(" seen ")?.0.rsplit_once(' ')?;
        let (x, y) = corner.split_once(' ')?;
        let (w, h) = size.split_once('x')?;
        let n = |v: &str| Some(px(v.parse().ok()?));
        let r = gpui::Bounds::new(point(n(x)?, n(y)?), gpui::size(n(w)?, n(h)?));
        (at.contains(&r.origin) && at.contains(&r.bottom_right())).then_some(())
    };
    let mut looks: Vec<_> = (cx.scene().iter())
        .filter(|line| line.contains(" quad ") && within(line).is_some())
        .map(|line| {
            let part = line.split_once(" seen ").unwrap().1;
            let mut words = part.splitn(6, ' ').skip(3);
            let (kind, _, look) = (words.next(), words.next(), words.next());
            format!("{} {}", kind.unwrap(), look.unwrap())
        })
        .collect();
    looks.sort();
    looks
}

#[gpui::test]
fn a_dropped_tile_is_drawn_in_full_from_its_first_frame_at_rest(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    with_branches(&wb, cx, &[3, 4]);
    let chat = rect_of(&wb, cx, 1);
    let m = Modifiers::default();
    let on_chat = screen(&wb, cx, (chat.x + 30., chat.y + chat.h / 2.));
    wb.update(cx, |t, cx| {
        for w in t.windows.values() {
            w.update(cx, |w, _| w.stand());
        }
    });
    click_on(cx, "win-4");
    cx.simulate_mouse_move(on_chat, None, m);
    settle(&wb, cx);
    let in_full = look_of(cx, "win-4");
    assert!(!in_full.is_empty());
    let all_in = |looks: Vec<String>| in_full.iter().all(|l| looks.contains(l));
    for how in ["esc", "drop"] {
        let grab = head_of(cx, 4).center();
        cx.simulate_mouse_move(grab, None, m);
        cx.simulate_mouse_down(grab, MouseButton::Left, m);
        cx.simulate_mouse_move(on_chat, Some(MouseButton::Left), m);
        wb.update(cx, |t, _| t.play_held());
        settle(&wb, cx);
        assert!(!all_in(look_of(cx, "win-4")), "{how}: held at 90%");
        if how == "esc" {
            cx.simulate_keystrokes("escape");
        }
        cx.simulate_mouse_up(on_chat, MouseButton::Left, m);
        cx.run_until_parked();
        let mut frames = 0;
        while wb.read_with(cx, |t, _| t.carrying.is_some()) {
            assert!(frames < 100, "{how}: it lands");
            frames += 1;
            wb.update(cx, |t, cx| {
                t.frozen_ms = Some(t.now_ms() + 10.);
                cx.notify();
            });
            cx.run_until_parked();
        }
        assert!(frames > 5, "{how}: motion is on");
        let looks = look_of(cx, "win-4");
        assert!(all_in(looks.clone()), "{how}: {in_full:#?} {looks:#?}");
        settle(&wb, cx);
    }
}

#[gpui::test]
fn a_held_tile_goes_home_without_an_undo_step(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    with_branches(&wb, cx, &[3, 4]);
    let undo = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let m = &t.live_ref().unwrap().model;
            let next = m.undo.next(m.surface().unwrap(), true);
            next.map(|e| e.label.clone())
        })
    };
    let before = undo(&wb, cx);
    sent(&wb, cx);
    let (chat, own) = (rect_of(&wb, cx, 1), rect_of(&wb, cx, 4));
    let m = Modifiers::default();
    let grab = head_of(cx, 4).center();
    let on_chat = screen(&wb, cx, (chat.x + 30., chat.y + chat.h / 2.));
    let gap = screen(&wb, cx, (chat.x + chat.w + 5., chat.y + chat.h / 2.));
    let away = screen(&wb, cx, (own.x + own.w + 90., own.y + 200.));
    let left = Some(MouseButton::Left);
    for how in ["esc", "lost", "focus", "gap", "away"] {
        cx.simulate_mouse_move(grab, None, m);
        cx.simulate_mouse_down(grab, MouseButton::Left, m);
        cx.simulate_mouse_move(on_chat, left, m);
        settle(&wb, cx);
        assert!(wb.read_with(cx, |t, _| t.in_hand()), "{how}");
        let mut to = on_chat;
        match how {
            "esc" => cx.simulate_keystrokes("escape"),
            "lost" => cx.simulate_mouse_move(on_chat, None, m),
            "focus" => cx.deactivate_window(),
            "gap" => to = gap,
            _ => to = away,
        }
        cx.run_until_parked();
        cx.simulate_mouse_up(to, MouseButton::Left, m);
        settle(&wb, cx);
        assert!(wb.read_with(cx, |t, _| t.carrying.is_none()), "{how}");
        assert!(
            sections_saved(&sent(&wb, cx)).is_empty(),
            "{how}: nothing saved"
        );
        assert_eq!(undo(&wb, cx), before, "{how}: no undo step");
        assert_eq!(rect_of(&wb, cx, 4), own, "{how}");
        cx.update(|w, _| w.activate_window());
        cx.run_until_parked();
    }
}

#[gpui::test]
fn a_tile_dropped_offline_goes_home_and_says_why(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    with_branches(&wb, cx, &[3, 4]);
    let layout = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.layout.clone())
    };
    let (own, saved) = (rect_of(&wb, cx, 4), layout(&wb, cx));
    let chat = rect_of(&wb, cx, 1);
    let to = screen(&wb, cx, (chat.x + 30., chat.y + chat.h / 2.));
    let at = head_of(cx, 4).center();
    wb.update(cx, |t, _| t.live_mut().unwrap().model.connected = false);
    drag_by(cx, at, to - at);
    settle(&wb, cx);
    assert_eq!(rect_of(&wb, cx, 4), own);
    assert_eq!(layout(&wb, cx), saved);
    assert!(sent(&wb, cx).is_empty());
    let status = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
    assert_eq!(status, "not connected");
}

#[gpui::test]
fn a_tab_pulled_out_of_a_stack_becomes_a_window_of_its_own(cx: &mut TestAppContext) {
    use crate::canvas::{drag, relax::Mover, views_window};
    let (wb, cx) = open_with_views(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let d = l.sections[0].clone();
            let mut s = d.layout.clone();
            assert_eq!(views_window::add(&mut s, &d.open), 2);
            let mover = Mover {
                section: d.id,
                dir: None,
            };
            drag::arrange_live(l, &d.layout, s, mover, "add a Views window");
            l.dirty = true;
        });
    });
    cx.run_until_parked();
    sent(&wb, cx);
    let views = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| -> Vec<i64> {
        wb.read_with(cx, |t, _| {
            let tiled = t.scene.sections.iter().filter_map(|s| s.tiled.as_ref());
            tiled.flat_map(|s| s.views.iter().map(|v| v.id)).collect()
        })
    };
    assert_eq!(views(&wb, cx), [2], "one tile, tab 2 in front");
    let tab = bounds(cx, "views-tab-2").center();
    let chat = rect_of(&wb, cx, 1);
    let to = screen(&wb, cx, (chat.x + 30., chat.y + chat.h / 2.));
    let m = Modifiers::default();
    cx.simulate_mouse_move(tab, None, m);
    cx.simulate_mouse_down(tab, MouseButton::Left, m);
    cx.simulate_mouse_move(to, Some(MouseButton::Left), m);
    settle(&wb, cx);
    assert_eq!(
        views(&wb, cx),
        [2],
        "its window stays while the miniature is held"
    );
    cx.simulate_mouse_up(to, MouseButton::Left, m);
    settle(&wb, cx);
    assert_eq!(views(&wb, cx), [2, 1]);
    assert_eq!(sections_saved(&sent(&wb, cx)).len(), 1);
    let status = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
    assert_eq!(status, "Views 2 has a place of its own (u undoes)");
}

#[gpui::test]
fn the_canvas_may_zoom_while_a_tile_is_held(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    with_branches(&wb, cx, &[3, 4]);
    let chat = rect_of(&wb, cx, 1);
    let m = Modifiers::default();
    let grab = head_of(cx, 4).center();
    cx.simulate_mouse_move(grab, None, m);
    cx.simulate_mouse_down(grab, MouseButton::Left, m);
    let left = Some(MouseButton::Left);
    let at = screen(&wb, cx, (chat.x + 30., chat.y + chat.h / 2.));
    cx.simulate_mouse_move(at, left, m);
    settle(&wb, cx);
    wb.update(cx, |t, cx| {
        t.camera.zoom = 0.5;
        t.camera.pan.x = f32::from(at.x) - (chat.x + chat.w / 2.) * 0.5;
        t.camera.pan.y = f32::from(at.y) - (chat.y + chat.h * 0.97) * 0.5;
        cx.notify();
    });
    settle(&wb, cx);
    let hand = bounds(cx, "in-hand");
    assert!(hand.contains(&at), "{hand:?} at {at:?}");
    let mark = bounds(cx, "landing-box");
    assert!(mark.origin.y > screen(&wb, cx, (0., chat.y + chat.h * 0.3)).y);
    cx.simulate_mouse_up(at, MouseButton::Left, m);
    settle(&wb, cx);
    let (c, b) = (rect_of(&wb, cx, 1), rect_of(&wb, cx, 4));
    assert!(b.x == c.x && b.y > c.y, "under the chat: {b:?} {c:?}");
    assert_eq!(sections_saved(&sent(&wb, cx)).len(), 1);
}

#[gpui::test]
fn the_chat_tab_moves_the_section_and_never_the_chat_within_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    with_branches(&wb, cx, &[3]);
    let (chat, branch) = (rect_of(&wb, cx, 1), rect_of(&wb, cx, 3));
    let tab = bounds(cx, "win-tab-frame-1").center();
    drag_by(cx, tab, point(px(200.), px(40.)));
    let saved = sections_saved(&sent(&wb, cx));
    assert_eq!(saved.len(), 1);
    let (c2, b2) = (rect_of(&wb, cx, 1), rect_of(&wb, cx, 3));
    assert!(c2.x > chat.x + 100., "it moved: {chat:?} to {c2:?}");
    assert_eq!(b2.x - c2.x, branch.x - chat.x);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.dirty = true;
        l.model.undo();
        assert_eq!(l.model.status, "undid move section");
    });
}

#[gpui::test]
fn the_views_tab_dragged_onto_the_chat_lands_first_beside_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_views(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    with_branches(&wb, cx, &[3]);
    sent(&wb, cx);
    let chat = rect_of(&wb, cx, 1);
    let m = Modifiers::default();
    let grab = bounds(cx, "views-win-tab").center();
    let to = screen(&wb, cx, (chat.x + 30., chat.y + chat.h / 2.));
    cx.simulate_mouse_move(grab, None, m);
    cx.simulate_mouse_down(grab, MouseButton::Left, m);
    cx.simulate_mouse_up(grab, MouseButton::Left, m);
    cx.run_until_parked();
    assert!(
        sections_saved(&sent(&wb, cx)).is_empty(),
        "a plain press saves nothing"
    );
    cx.simulate_mouse_down(grab, MouseButton::Left, m);
    cx.simulate_mouse_move(grab + point(px(2.), px(0.)), Some(MouseButton::Left), m);
    cx.run_until_parked();
    wb.read_with(cx, |t, _| assert!(!t.in_hand(), "under 5 px: no drag"));
    let full = bounds(cx, "views-win-tab").size;
    cx.simulate_mouse_move(to, Some(MouseButton::Left), m);
    settle(&wb, cx);
    bounds(cx, "landing-box");
    let tab = bounds(cx, "views-win-tab");
    assert!(tab.contains(&to), "it hangs from the pointer: {tab:?}");
    let part = tab.size.height / full.height;
    assert!((part - 0.55).abs() < 0.03, "at 55 percent: {part}");
    assert!(
        sections_saved(&sent(&wb, cx)).is_empty(),
        "nothing saved while held"
    );
    cx.simulate_mouse_up(to, MouseButton::Left, m);
    cx.run_until_parked();
    let saved = sections_saved(&sent(&wb, cx));
    assert_eq!(saved.len(), 1);
    let leaves = saved[0][0].tree.as_ref().unwrap().leaves();
    use clerse_protocol::SectionTile::{Branch, Views};
    assert_eq!(leaves, [&Views(1), &Branch(3)]);
    wb.read_with(cx, |t, _| {
        assert!(!t.in_hand(), "the drag ends");
        let l = t.live_ref().unwrap();
        assert_eq!(l.model.status, "Views moved (u undoes)");
        let m = &l.model;
        let next = m.undo.next(m.surface().unwrap(), true);
        assert_eq!(next.map(|e| e.label.as_str()), Some("move a tile"));
    });
}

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
    draw(cx);
    let calls = sent(&wb, cx);
    let saved = sections_saved(&calls);
    let new = saved.iter().flatten().find(|s| s.root == 10);
    let new = new.expect("the new chat's place is stored");
    assert_eq!(
        (new.x as f32, new.y as f32),
        (first.x, first.y + first.h + 120. - section::HEAD as f32),
        "from the section above to the chat"
    );
    assert_eq!(wb.read_with(cx, |t, _| t.target_camera().zoom), 0.8);
}

#[gpui::test]
fn the_only_chat_closed_and_reopened_stores_no_place_and_is_shown(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    let section = wb.read_with(cx, |t, _| t.scene.sections[0].rect);
    let set_canvas = |cx: &mut VisualTestContext, off: bool| {
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            let mut root = node(1, None, Role::User);
            root.content.off_canvas = off;
            l.model.apply(Event::NodeUpdated { node: root });
            l.dirty = true;
        });
        draw(cx);
    };
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.select(Some(2));
        let placed = l.sections[0].layout.clone();
        l.model.layout.as_mut().unwrap().sections = vec![placed];
    });
    set_canvas(cx, true);
    let calls = sent(&wb, cx);
    assert!(
        sections_saved(&calls)
            .iter()
            .flatten()
            .all(|s| s.root != NO_CHAT),
        "a place was stored for the New chat window: {calls:?}"
    );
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
            camera::cam_fit(camera::chat_fit_box(section), vp),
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

#[gpui::test]
fn the_camera_goes_to_the_chat_a_close_or_its_undo_selects(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    let tell = |cx: &mut VisualTestContext, off: bool| {
        let mut root = node(3, None, Role::User);
        root.content.off_canvas = off;
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            l.model.apply(Event::NodeUpdated { node: root });
            l.dirty = true;
        });
        draw(cx);
    };
    let away = |cx: &mut VisualTestContext| {
        wb.update(cx, |t, _| {
            t.glide = None;
            t.camera.zoom = 0.5;
            t.camera.pan = point(-3000., -3000.);
        });
    };
    tell(cx, false);
    wb.update_in(cx, |t, w, cx| {
        t.live_mut().unwrap().model.select(Some(3));
        t.close_window(3, w, cx);
    });
    away(cx);
    tell(cx, true);
    fits_section(&wb, cx, 1);
    away(cx);
    cx.simulate_keystrokes("u");
    tell(cx, false);
    wb.read_with(cx, |t, _| assert_eq!(t.scene.selected, Some(3)));
    fits_section(&wb, cx, 3);

    wb.update_in(cx, |t, w, cx| {
        t.live_mut().unwrap().model.select(Some(2));
        t.close_window(3, w, cx);
    });
    draw(cx);
    away(cx);
    tell(cx, true);
    let zoom = wb.read_with(cx, |t, _| t.target_camera().zoom);
    assert_eq!(zoom, 0.5, "chat 3 was not the selected one");
}

#[gpui::test]
fn a_chat_picked_in_the_list_is_shown_whole(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        for n in [node(3, None, Role::User), node(4, Some(3), Role::Assistant)] {
            l.model.apply(Event::NodeCreated { node: n });
        }
        l.model.select(Some(2));
        l.dirty = true;
    });
    draw(cx);
    let mut pick = |zoom: f32, key: &str| {
        wb.update(cx, |t, _| {
            t.glide = None;
            t.camera.zoom = zoom;
            t.camera.pan = point(0., 0.);
        });
        click_on(cx, "crumb-thread");
        cx.simulate_keystrokes(key);
        cx.simulate_keystrokes("enter");
        draw(cx);
        wb.read_with(cx, |t, _| (t.scene.selected, t.target_camera().zoom))
    };
    let (selected, zoom) = pick(0.9, "down");
    assert_eq!((selected, zoom), (Some(3), 0.9));
    assert_eq!(pick(0.26, "up").0, Some(1));
    fits_section(&wb, cx, 1);
}

#[gpui::test]
fn typing_ends_with_the_chat_it_was_in(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        for n in [node(3, None, Role::User), node(5, None, Role::User)] {
            l.model.apply(Event::NodeCreated { node: n });
        }
        l.model.select(Some(3));
        l.dirty = true;
    });
    draw(cx);
    cx.simulate_keystrokes("enter");
    let types = |cx: &mut VisualTestContext| {
        cx.update(|w, cx| wb.read(cx).input.read(cx).focus.is_focused(w))
    };
    assert!(types(cx));
    wb.update_in(cx, |t, w, cx| t.close_window(5, w, cx));
    draw(cx);
    assert!(types(cx), "it types in chat 3");
    wb.update_in(cx, |t, w, cx| t.close_window(3, w, cx));
    draw(cx);
    assert!(!types(cx));
}

pub(super) fn open_new_chat(
    cx: &mut TestAppContext,
) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_small(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.nodes.clear();
        l.model.selected = None;
        l.dirty = true;
    });
    draw(cx);
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera_auto = false;
        t.camera.zoom = 0.4;
        t.camera.pan = point(0., 0.);
    });
    sent(&wb, cx);
    (wb, cx)
}

#[gpui::test]
fn an_empty_chat_says_what_went_wrong_under_its_box(cx: &mut TestAppContext) {
    let (wb, cx) = open_new_chat(cx);
    wb.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let at = cx.debug_bounds("composer-box").unwrap();
    assert!(cx.debug_bounds("composer-status").is_none());
    wb.update(cx, |t, cx| {
        let l = t.live_mut().unwrap();
        l.model
            .on_unreachable(crate::state::NoDaemon::Newer { replaced: true });
        l.dirty = true;
        cx.notify();
    });
    cx.run_until_parked();
    let said = cx.debug_bounds("composer-status").expect("it says so");
    assert!(said.top() > at.bottom(), "{said:?} {at:?}");
    assert_eq!(cx.debug_bounds("composer-box"), Some(at));
}

#[gpui::test]
fn the_crumbs_list_opens_on_an_empty_workspace(cx: &mut TestAppContext) {
    let (wb, cx) = open_new_chat(cx);
    click_on(cx, "crumb-title");
    wb.read_with(cx, |t, _| {
        let rows = crate::app::switcher::rows(&t.scene);
        assert_eq!(
            rows.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(),
            ["New chat"]
        );
        assert_eq!(t.switcher, Some(0));
    });
    assert!(cx.debug_bounds("chat-switcher").is_some());
}

#[gpui::test]
fn the_new_chat_window_moves_resizes_and_hands_its_box_to_the_first_chat(cx: &mut TestAppContext) {
    let (wb, cx) = open_new_chat(cx);
    let start = frame(&wb, cx);
    let head = head_of(cx, EMPTY_WIN).origin + point(px(20.), px(8.));
    drag_by(cx, head, point(px(40.), px(20.)));
    let moved = frame(&wb, cx);
    assert_eq!((moved.x - start.x, moved.y - start.y), (100., 50.));
    let edge = bounds(cx, "section-Right").center();
    drag_by(cx, edge, point(px(20.), px(0.)));
    let wide = frame(&wb, cx);
    assert_eq!((wide.w, wide.h), (moved.w + 50., moved.h));
    assert!(cx.debug_bounds("win-min-frame-0").is_none(), "no dead -");
    assert!(cx.debug_bounds("win-max-frame-0").is_some());
    let calls = sent(&wb, cx);
    assert!(
        sections_saved(&calls).is_empty(),
        "nothing to store: {calls:?}"
    );

    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.apply(Event::NodeCreated {
            node: node(1, None, Role::User),
        });
        l.dirty = true;
    });
    draw(cx);
    assert_eq!(frame(&wb, cx), wide, "the chat stands where New chat did");
    let saved = sections_saved(&sent(&wb, cx));
    assert_eq!(saved.last().map(|s| s[0].root), Some(1));
}

#[gpui::test]
fn the_tab_of_a_tile_ends_before_the_mode_pill(cx: &mut TestAppContext) {
    let (wb, cx) = super::views_windows::open_with_branch_card(cx);
    draw(cx);
    let zoom = wb.read_with(cx, |t, _| t.camera.zoom);
    let stand_apart = |cx: &mut VisualTestContext, left, right, want: f32| {
        let gap = f32::from(bounds(cx, right).left() - bounds(cx, left).right()) / zoom;
        assert!((gap - want).abs() < 1.5, "{left} to {right}: {gap}");
    };
    let (tab, remote, pill) = ("win-tab-frame-1", "remote-1", "win-mode-frame-1");
    stand_apart(cx, tab, remote, 20.);
    stand_apart(cx, remote, pill, 12.);

    account_of(&wb, cx, (1, 1, CODEX));
    assert!(cx.debug_bounds(remote).is_none());
    stand_apart(cx, tab, pill, 20.);
}

#[gpui::test]
fn the_windows_of_a_section_are_those_that_name_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let mut branch = node(3, Some(2), Role::User);
    branch.content.branch_head = true;
    let nodes = [
        node(1, None, Role::User),
        node(2, Some(1), Role::Assistant),
        branch,
        node(5, None, Role::User),
    ];
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            (l.model).on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
        });
    });
    draw(cx);
    wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        assert_eq!([1, 3, 5].map(|w| l.section_of(w)), [1, 1, 5]);
        for (chat, win) in [1, 3, 5].iter().flat_map(|c| [1, 2, 3, 5].map(|w| (*c, w))) {
            let named = l.section_of(win) == chat;
            assert_eq!(l.in_section(chat)(win), named, "{win} in {chat}");
        }
    });
}
