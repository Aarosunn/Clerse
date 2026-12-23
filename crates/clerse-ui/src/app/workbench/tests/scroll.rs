use super::*;

const LINES: f32 = 3.;

pub(super) fn notch(at: Point<Pixels>, by: Point<f32>) -> ScrollWheelEvent {
    ScrollWheelEvent {
        position: at,
        delta: ScrollDelta::Lines(by * LINES),
        ..Default::default()
    }
}

fn down(at: Point<Pixels>, notches: f32) -> ScrollWheelEvent {
    notch(at, point(0., -notches))
}

type Offset<'a> = &'a dyn Fn(&mut VisualTestContext) -> Pixels;

fn turns_back_at_once(cx: &mut VisualTestContext, at: Point<Pixels>, offset: Offset, of: &str) {
    cx.simulate_event(down(at, -1000.));
    let top = offset(cx);
    cx.simulate_event(down(at, 1.));
    let whole = offset(cx) - top;
    assert!(whole < px(-10.), "{of}: a notch is {whole:?}");
    for part in [1., 0.125] {
        for past in [0, 1, 50] {
            cx.simulate_event(down(at, 1000.));
            let end = offset(cx);
            cx.simulate_events((0..past).map(|_| down(at, 1.)).chain([down(at, -part)]));
            let by = offset(cx) - end;
            let want = -whole * part;
            assert!(
                (by - want).abs() < px(1.),
                "{of}: {past} past the end, then {by:?}, not {want:?}"
            );
            cx.simulate_event(down(at, -1000.));
            let top = offset(cx);
            cx.simulate_events((0..past).map(|_| down(at, -1.)).chain([down(at, part)]));
            let by = top - offset(cx);
            assert!(
                (by - want).abs() < px(1.),
                "{of}: {past} past the top, then {by:?}, not {want:?}"
            );
        }
    }
}

fn chat_offset(wb: &Entity<Workbench>, id: WinId, cx: &mut VisualTestContext) -> Pixels {
    wb.read_with(cx, |t, cx| t.windows[&id].read(cx).scroll.offset().y)
}

fn over(wb: &Entity<Workbench>, id: WinId, cx: &mut VisualTestContext) -> Point<Pixels> {
    wb.read_with(cx, |t, cx| t.windows[&id].read(cx).scroll.bounds().center())
}

fn says(wb: &Entity<Workbench>, cx: &mut VisualTestContext, lines: usize) {
    let delta = Event::AssistantDelta {
        node_id: 4,
        text: "a line\n\n".repeat(lines),
        offset: None,
    };
    incoming(wb, cx, Incoming::msg(ServerMsg::event(delta)));
}

#[gpui::test]
fn a_notch_back_from_either_end_of_a_chat_moves_it_a_whole_notch(cx: &mut TestAppContext) {
    for zoom in [0.35, 1., 1.5] {
        let (wb, cx) = open_live(cx);
        cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
        super::stream::start_turn(&wb, cx);
        says(&wb, cx, 60);
        advance_chats(cx, 8.);
        wb.update(cx, |t, cx| t.set_zoom(zoom, point(800., 400.), cx));
        advance_chats(cx, 1.);
        let at = over(&wb, 1, cx);
        turns_back_at_once(
            cx,
            at,
            &|cx| chat_offset(&wb, 1, cx),
            &format!("zoom {zoom}"),
        );

        cx.simulate_event(down(at, 1000.));
        cx.simulate_event(down(at, -0.125));
        let read_at = chat_offset(&wb, 1, cx);
        says(&wb, cx, 20);
        advance_chats(cx, 2.);
        assert_eq!(chat_offset(&wb, 1, cx), read_at, "the reply grew under it");
        cx.simulate_event(down(at, 1000.));
        says(&wb, cx, 20);
        advance_chats(cx, 3.);
        let max = wb.read_with(cx, |t, cx| {
            t.windows[&1].read(cx).scroll.max_offset().height
        });
        assert_eq!(chat_offset(&wb, 1, cx), -max, "at its end it follows");
    }
}

#[gpui::test]
fn a_notch_back_from_either_end_of_a_view_moves_it_a_whole_notch(cx: &mut TestAppContext) {
    for zoom in [0.35, 1.] {
        for body in bodies() {
            let kind = format!("{:?}", std::mem::discriminant(&body));
            let mut scene = fixtures::load("canvas-1").unwrap();
            scene.windows.iter_mut().find(|w| w.id == 1).unwrap().body = body;
            let (wb, cx) = open(scene, cx);
            cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
            wb.update(cx, |t, cx| t.set_zoom(zoom, point(800., 400.), cx));
            advance_chats(cx, 1.);
            let at = over(&wb, 1, cx);
            turns_back_at_once(
                cx,
                at,
                &|cx| chat_offset(&wb, 1, cx),
                &format!("{kind} at {zoom}"),
            );
        }
    }
}

fn bodies() -> Vec<Body> {
    let long = "a long line of a file that is wider than its window ".repeat(12);
    let lines: Vec<String> = (0..200).map(|i| format!("{i} {long}")).collect();
    let text = |n: usize| {
        (0..200)
            .map(|i| format!("line {}\n", i * n))
            .collect::<String>()
    };
    vec![
        Body::Code {
            lines: lines.clone().into(),
            lang: crate::canvas::scene::CodeLang::Plain,
            first: 1,
            footer: None,
        },
        Body::Terminal {
            lines: lines.into(),
            footer: None,
        },
        Body::Unified {
            path: "a.rs".into(),
            rows: crate::derive::unified(&text(1), &text(2)).into(),
            banner: None,
            new_file: false,
            hunks: Default::default(),
        },
    ]
}
