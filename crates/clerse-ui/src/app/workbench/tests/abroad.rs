//! Cards in another chat's section.

use super::*;
use crate::canvas::scene::Rect;
use crate::viewer::view_win;

/// [`open_with_views`] and a second chat 10 (10 asks, 11 answers) under it, with card 1 in a Views
/// window there when `over`. Both sections are stored; chat 1 is selected.
fn open_two(over: bool, cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_with_views(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        for (id, parent, role) in [(10, None, Role::User), (11, Some(10), Role::Assistant)] {
            let mut node = node(id, parent, role);
            node.content.text = format!("chat ten {id}");
            l.model.apply(Event::NodeCreated { node });
        }
        l.dirty = true;
    });
    draw(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let mut all: Vec<_> = l.sections.iter().map(|d| d.layout.clone()).collect();
        (all[1].x, all[1].y) = (all[0].x, all[0].y + 2000.);
        if over {
            for w in &mut all[0].windows {
                w.cards.retain(|c| *c != 1);
            }
            all[1].windows = vec![clerse_protocol::ViewsWindow {
                id: 1,
                cards: vec![1],
                ..Default::default()
            }];
        }
        let calls = l.model.arrange(&[], &all, None);
        l.send_all(calls);
        l.model.select(Some(2));
        l.dirty = true;
    });
    draw(cx);
    sent(&wb, cx);
    (wb, cx)
}

/// The rect of window `id` on the screen as the camera is going to show it.
fn going_to(wb: &Entity<Workbench>, cx: &mut VisualTestContext, id: WinId) -> Rect {
    let r = rect_of(wb, cx, id);
    let c = wb.read_with(cx, |t, _| t.target_camera());
    Rect {
        x: c.pan.x + r.x * c.zoom,
        y: c.pan.y + r.y * c.zoom,
        w: r.w * c.zoom,
        h: r.h * c.zoom,
    }
}

/// `cardShow`: the owner's Views list and a second click on the file both take the camera to the
/// card in the other section, and make no second one.
#[gpui::test]
fn asking_for_a_card_in_another_section_moves_the_camera_there(cx: &mut TestAppContext) {
    let (wb, cx) = open_two(true, cx);
    let home = wb.read_with(cx, |t, _| t.target_camera().pan);
    let asks: [fn(&mut Workbench, &mut Context<Workbench>); 3] = [
        |t, cx| t.open_view(1, cx),
        |t, cx| t.open_tool(2, 0, cx),
        |t, cx| t.toggle_message_views(2, Some(0), cx),
    ];
    for (i, ask) in asks.into_iter().enumerate() {
        wb.update(cx, |t, _| {
            t.glide = None;
            t.camera.pan = home;
        });
        draw(cx);
        wb.update(cx, ask);
        draw(cx);
        let r = going_to(&wb, cx, view_win(1));
        let c = wb.read_with(cx, |t, _| t.last_canvas.unwrap());
        let off = (
            r.x + r.w / 2. - c.x - c.w / 2.,
            r.y + r.h / 2. - c.y - c.h / 2.,
        );
        assert!(off.0.abs() < 1. && off.1.abs() < 1., "ask {i}: {off:?}");
        let calls = sent(&wb, cx);
        let made = |c: &Call| matches!(c, Call::ViewCreate { .. } | Call::ViewUpdate { .. });
        assert!(!calls.iter().any(made), "ask {i}: {calls:?}");
    }
    // One in its own section lights where it is.
    wb.update(cx, |t, cx| {
        t.camera.pan = home;
        t.glide = None;
        t.open_view(2, cx);
    });
    draw(cx);
    assert_eq!(wb.read_with(cx, |t, _| t.target_camera().pan), home);
}

/// What is stored of each section: its chat, and the cards of its Views windows.
fn cards_in(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<(i64, Vec<i64>)> {
    wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap().model.layout.clone().unwrap();
        let of = |s: &clerse_protocol::SectionLayout| {
            s.windows.iter().flat_map(|w| w.cards.clone()).collect()
        };
        l.sections.iter().map(|s| (s.root, of(s))).collect()
    })
}

fn link(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> (Option<i64>, bool) {
    wb.read_with(cx, |t, _| {
        let v = &t.live_ref().unwrap().model.views;
        let v = v.iter().find(|v| v.id == 2).unwrap();
        (v.linked_id, v.place.is_some())
    })
}

/// `cardDrag` across: a tiled card and a loose one, dropped in the other chat's section, open a
/// Views window there. One `canvas.set`, one `view.update`, one undo step; that chat and window are
/// selected and the camera stays. `u` puts both sections and the link back.
#[gpui::test]
fn a_card_dropped_in_another_section_moves_there(cx: &mut TestAppContext) {
    use super::sections::{screen, settle};
    let (wb, cx) = open_two(false, cx);
    let (m, left) = (Modifiers::default(), Some(MouseButton::Left));
    for loose in [false, true] {
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            l.model.select(Some(2));
            let v = l.model.views.iter_mut().find(|v| v.id == 2).unwrap();
            v.place = loose.then_some(clerse_protocol::ViewPlace {
                x: 1400.,
                y: 1200.,
                w: 420.,
                h: 300.,
            });
            l.dirty = true;
        });
        draw(cx);
        wb.update(cx, |t, _| {
            t.glide = None;
            t.camera_auto = false;
            t.camera.zoom = 0.3;
            t.camera.pan = point(100., 40.);
        });
        draw(cx);
        sent(&wb, cx);
        let before = (cards_in(&wb, cx), link(&wb, cx));
        assert_eq!(before.1, (None, loose));
        let camera = wb.read_with(cx, |t, _| t.target_camera());
        let grab = super::windows::head_of(cx, view_win(2)).center();
        let chat = rect_of(&wb, cx, 10);
        let to = screen(&wb, cx, (chat.x + chat.w / 2., chat.y + chat.h / 2.));
        cx.simulate_mouse_move(grab, None, m);
        cx.simulate_mouse_down(grab, MouseButton::Left, m);
        cx.simulate_mouse_move(to, left, m);
        settle(&wb, cx);
        assert!(sent(&wb, cx).is_empty(), "nothing before the drop");
        cx.simulate_mouse_up(to, MouseButton::Left, m);
        settle(&wb, cx);

        let calls = sent(&wb, cx);
        let kinds: Vec<_> = (calls.iter())
            .map(|c| match c {
                Call::CanvasSet { .. } => "set",
                Call::ViewUpdate { .. } => "view",
                _ => "other",
            })
            .collect();
        assert_eq!(kinds, ["set", "view"], "{calls:?}");
        assert_eq!(cards_in(&wb, cx), [(1, vec![1]), (10, vec![2])]);
        assert_eq!(link(&wb, cx), (Some(10), false));
        wb.read_with(cx, |t, _| {
            let l = t.live_ref().unwrap();
            let next = l.model.undo.next(l.model.surface().unwrap(), true);
            let label = if loose {
                "tile View ls"
            } else {
                "move View ls"
            };
            assert_eq!(next.map(|e| e.label.as_str()), Some(label));
            let said = "View ls moved to the section of chat ten 10 (u undoes)";
            assert_eq!(l.model.status, said);
            assert_eq!(l.model.selected, Some(11));
            let lit = l.ui.lit.map(|l| l.on);
            assert_eq!(lit, Some(crate::derive::LitOn::Views(10, 1)));
            assert_eq!(t.target_camera(), camera, "the camera stays");
            let w = t.scene.windows.iter().find(|w| w.id == view_win(2));
            assert!(w.unwrap().meta.is_some(), "it names its chat");
        });
        cx.simulate_keystrokes("escape u");
        draw(cx);
        assert_eq!((cards_in(&wb, cx), link(&wb, cx)), before);
    }
}

/// Over the chat of another section that has a Views window there is no place for a tiled card.
#[gpui::test]
fn beside_the_views_window_of_another_section_a_card_goes_home(cx: &mut TestAppContext) {
    use super::sections::{screen, settle};
    let (wb, cx) = open_two(true, cx);
    wb.update(cx, |t, _| {
        t.camera_auto = false;
        t.camera.zoom = 0.3;
        t.camera.pan = point(100., 40.);
    });
    draw(cx);
    let (m, left) = (Modifiers::default(), Some(MouseButton::Left));
    for (over, cards) in [
        (10, [(1, vec![2]), (10, vec![1])]),
        (view_win(1), [(1, vec![]), (10, vec![1, 2])]),
    ] {
        let grab = super::windows::head_of(cx, view_win(2)).center();
        let r = rect_of(&wb, cx, over);
        let to = screen(&wb, cx, (r.x + r.w / 2., r.y + r.h - 20.));
        cx.simulate_mouse_move(grab, None, m);
        cx.simulate_mouse_down(grab, MouseButton::Left, m);
        cx.simulate_mouse_move(to, left, m);
        settle(&wb, cx);
        cx.simulate_mouse_up(to, MouseButton::Left, m);
        settle(&wb, cx);
        assert_eq!(cards_in(&wb, cx), cards);
    }
}

/// Onto the symbol of a minimised Views window in another section: the card goes in, the window
/// stays minimised, the user's chat stays selected and the camera does not move, although that
/// chat's section lost its Views window.
#[gpui::test]
fn a_card_dropped_on_a_symbol_of_another_section_leaves_the_camera(cx: &mut TestAppContext) {
    use super::sections::{screen, settle};
    let (wb, cx) = open_two(true, cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let mut all: Vec<_> = l.sections.iter().map(|d| d.layout.clone()).collect();
        all[1].windows[0].minimised = true;
        let calls = l.model.arrange(&[], &all, None);
        l.send_all(calls);
        l.dirty = true;
    });
    draw(cx);
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera_auto = false;
        t.camera.zoom = 0.3;
        t.camera.pan = point(100., 40.);
    });
    draw(cx);
    sent(&wb, cx);
    let camera = wb.read_with(cx, |t, _| t.target_camera());
    let at = wb.read_with(cx, |t, _| {
        let d = &t.live_ref().unwrap().sections[1];
        crate::canvas::landing::symbol_rects(d).next().unwrap().1
    });
    let to = screen(&wb, cx, (at.x + at.w / 2., at.y + at.h / 2.));
    let grab = super::windows::head_of(cx, view_win(2)).center();
    let (m, left) = (Modifiers::default(), Some(MouseButton::Left));
    cx.simulate_mouse_move(grab, None, m);
    cx.simulate_mouse_down(grab, MouseButton::Left, m);
    cx.simulate_mouse_move(to, left, m);
    settle(&wb, cx);
    cx.simulate_mouse_up(to, MouseButton::Left, m);
    settle(&wb, cx);
    assert_eq!(cards_in(&wb, cx), [(1, vec![]), (10, vec![1, 2])]);
    assert_eq!(link(&wb, cx), (Some(10), false));
    wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        assert!(l.sections[1].layout.windows[0].minimised);
        assert_eq!(l.model.selected, Some(2));
        assert_eq!(t.target_camera(), camera, "the camera stays");
    });
}

/// The Hub's search found a canvas by its second chat, and Enter opens it from another canvas: that
/// chat shows, though the canvas was left with the camera on the first one. It stayed there when the
/// layout came after the messages.
#[gpui::test]
fn a_canvas_opened_at_a_chat_shows_it_wherever_its_camera_was(cx: &mut TestAppContext) {
    let (wb, cx) = open_two(false, cx);
    let (nodes, mut layout) = wb.update(cx, |t, _| {
        let m = &t.live_mut().unwrap().model;
        (m.nodes.clone(), m.saved_layout().unwrap().clone())
    });
    layout.camera = Some(clerse_protocol::Camera {
        x: 0.,
        y: 0.,
        zoom: 0.6,
    });
    let on_screen = |cx: &mut VisualTestContext| {
        let r = going_to(&wb, cx, 10);
        let c = wb.read_with(cx, |t, _| t.last_canvas.unwrap());
        r.y >= c.y && r.y + r.h <= c.y + c.h
    };
    for (search, shows) in [("chat ten", true), ("", false)] {
        open_workspace(&wb, cx, 2, &[]);
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                l.model.view = View::Menu;
                l.model.menu.filter = Some(search.into());
                l.model.menu.ws = Some(1);
                let list = Call::NodeList { project_id: 1 };
                l.model.on_response(&list, Ok(json!(nodes)));
                drop(l.model.key("enter"));
                assert_eq!(l.model.project, Some(1));
            })
        });
        draw(cx);
        let answer = |cx: &mut VisualTestContext, call: Call, v: serde_json::Value| {
            wb.update_in(cx, |t, w, cx| {
                t.with_live(w, cx, |l| drop(l.model.on_response(&call, Ok(v))))
            });
            draw(cx);
        };
        answer(cx, Call::NodeList { project_id: 1 }, json!(nodes));
        answer(cx, Call::CanvasGet { project_id: 1 }, json!(layout));
        assert_eq!(on_screen(cx), shows, "{search:?}");
    }
}
