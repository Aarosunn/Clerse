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
