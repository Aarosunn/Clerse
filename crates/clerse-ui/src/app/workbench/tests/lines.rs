use super::items::card_outside;
use super::*;
use crate::canvas::scene::LinkKind;

fn drawn_at_any_depth(cx: &mut VisualTestContext) -> Vec<String> {
    let without_order = |drawn: String| {
        let mut words: Vec<&str> = drawn.split(' ').collect();
        words.remove(8);
        words.join(" ")
    };
    cx.scene().into_iter().map(without_order).collect()
}

fn drawn_for_links(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<String> {
    draw(cx);
    let linked = drawn_at_any_depth(cx);
    let links = wb.update(cx, |t, _| std::mem::take(&mut t.scene.links));
    assert!(!links.is_empty(), "windows that are linked");
    draw(cx);
    let bare = drawn_at_any_depth(cx);
    wb.update(cx, |t, _| t.scene.links = links);
    (linked.into_iter())
        .filter(|drawn| !bare.contains(drawn))
        .collect()
}

#[gpui::test]
fn no_line_is_drawn_between_windows_for_any_kind_of_link(cx: &mut TestAppContext) {
    clerse_theme::motion::desktop_asks(true);
    let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
    super::sections::settle(&wb, cx);
    let mut lines = vec![];
    for kind in [LinkKind::Branch, LinkKind::ViewLinked, LinkKind::Attachment] {
        wb.update(cx, |t, _| {
            t.scene.links.iter_mut().for_each(|l| l.kind = kind);
        });
        lines.extend(
            drawn_for_links(&wb, cx)
                .into_iter()
                .map(|drawn| (kind, drawn)),
        );
    }
    assert!(lines.is_empty(), "{lines:#?}");
}

#[gpui::test]
fn no_line_is_drawn_to_a_card_while_its_chat_is_dragged_and_glides(cx: &mut TestAppContext) {
    clerse_theme::motion::desktop_asks(true);
    let (wb, cx) = open_live(cx);
    tool_ran(&wb, cx, "t0", "Bash", json!({ "command": "ls" }));
    card_outside(&wb, cx, 0);
    super::sections::settle(&wb, cx);
    let at_rest = drawn_for_links(&wb, cx);

    let (left, m) = (MouseButton::Left, Modifiers::default());
    let title = cx.debug_bounds("section-title").unwrap().center();
    let start = rect_of(&wb, cx, 1);
    cx.simulate_mouse_move(title, None, m);
    cx.simulate_mouse_down(title, left, m);
    let to = title + point(px(60.), px(45.));
    cx.simulate_mouse_move(to, left, m);
    assert_ne!(rect_of(&wb, cx, 1), start, "the chat is dragged");
    let dragged = drawn_for_links(&wb, cx);
    cx.simulate_mouse_up(to, left, m);
    super::sections::settle(&wb, cx);

    wb.update(cx, |t, _| {
        let ((x, y), zoom) = ((t.camera.pan.x, t.camera.pan.y), t.camera.zoom);
        t.glide = Some(crate::canvas::camera::Glide {
            from: ((x, y), zoom),
            to: ((x + 90., y - 60.), zoom),
            start_ms: t.now_ms(),
            dur_ms: 200.,
            ease: Default::default(),
        });
        t.frozen_ms = Some(t.now_ms() + 40.);
    });
    let gliding = drawn_for_links(&wb, cx);
    let glides = wb.read_with(cx, |t, _| t.glide.is_some());
    assert!(glides, "still on its way");

    let lines = [at_rest, dragged, gliding];
    assert!(lines.iter().all(Vec::is_empty), "{lines:#?}");
}
