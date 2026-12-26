use super::*;
use gpui::Bounds;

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

pub(super) fn chat_offset(wb: &Entity<Workbench>, id: WinId, cx: &mut VisualTestContext) -> Pixels {
    wb.read_with(cx, |t, cx| t.windows[&id].read(cx).scroll.offset().y)
}

fn over(wb: &Entity<Workbench>, id: WinId, cx: &mut VisualTestContext) -> Point<Pixels> {
    wb.read_with(cx, |t, cx| t.windows[&id].read(cx).scroll.bounds().center())
}

pub(super) fn says(wb: &Entity<Workbench>, cx: &mut VisualTestContext, lines: usize) {
    writes(wb, cx, "a line\n\n".repeat(lines));
}

fn writes(wb: &Entity<Workbench>, cx: &mut VisualTestContext, text: String) {
    let delta = Event::AssistantDelta {
        node_id: 4,
        text,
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

fn wide_blocks() -> [(&'static str, String); 2] {
    let code = format!("```\n{}\n```\n\n", "a_long_line_of_code ".repeat(40));
    let row = |of: &str| format!("|{}\n", format!(" {of} and more |").repeat(24));
    let table = row("Head") + &"|---".repeat(24) + "|\n" + &row("Cell") + "\n";
    [("code", code), ("table", table)]
}

fn bar(cx: &mut VisualTestContext) -> Option<(Bounds<Pixels>, Bounds<Pixels>)> {
    let bar = cx.debug_bounds("sideways");
    bar.zip(cx.debug_bounds("sideways-thumb"))
}

pub(super) fn bar_shows(cx: &mut VisualTestContext) -> bool {
    use clerse_theme::tokens::{SCROLL_THUMB_A, color_a};
    let fill = format!("{:?}", gpui::Background::from(color_a(SCROLL_THUMB_A)));
    cx.scene().iter().any(|drawn| drawn.contains(&fill))
}

#[gpui::test]
fn a_wide_block_of_a_chat_scrolls_sideways_and_the_chat_up_and_down(cx: &mut TestAppContext) {
    let none = Modifiers::default();
    for zoom in [0.5, 1.] {
        for (kind, text) in wide_blocks() {
            let of = format!("{kind} at {zoom}");
            let (wb, cx) = open_live(cx);
            cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
            super::stream::start_turn(&wb, cx);
            says(&wb, cx, 40);
            writes(&wb, cx, text);
            says(&wb, cx, 4);
            advance_chats(cx, 8.);
            wb.update(cx, |t, cx| t.set_zoom(zoom, point(800., 400.), cx));
            advance_chats(cx, 3.);
            let (track, start) = bar(cx).unwrap_or_else(|| panic!("{of}: no bar"));
            let over = point(track.center().x, track.top() - px(6.));
            let y = chat_offset(&wb, 1, cx);
            let left = |cx: &mut VisualTestContext| bar(cx).unwrap().1.left();
            let end = track.right() - start.size.width;

            cx.simulate_mouse_move(point(px(2.), px(2.)), None, none);
            advance_chats(cx, 3.);
            assert!(!bar_shows(cx), "{of}: no bar at rest");
            cx.simulate_mouse_move(over, None, none);
            draw(cx);
            assert!(bar_shows(cx), "{of}: the bar shows under the pointer");
            cx.simulate_mouse_move(point(px(2.), px(2.)), None, none);
            advance_chats(cx, 3.);
            assert!(!bar_shows(cx), "{of}: and goes with it");

            cx.simulate_event(notch(over, point(-1., 0.)));
            assert!(left(cx) > start.left(), "{of}: a notch sideways");
            cx.simulate_event(notch(over, point(-1000., 0.)));
            assert!((left(cx) - end).abs() < px(1.), "{of}: to its end");
            cx.simulate_event(notch(over, point(1., 0.)));
            assert!(left(cx) < end, "{of}: and back at once");
            assert_eq!(chat_offset(&wb, 1, cx), y, "{of}: the chat stays");
            cx.simulate_event(notch(over, point(1000., 0.)));

            let from = start.center();
            cx.simulate_mouse_move(from, None, none);
            cx.simulate_mouse_down(from, MouseButton::Left, none);
            let to = from + point(px(30.), px(-60.));
            cx.simulate_mouse_move(to, Some(MouseButton::Left), none);
            draw(cx);
            cx.simulate_mouse_up(to, MouseButton::Left, none);
            let by = left(cx) - start.left();
            assert!((by - px(30.)).abs() < px(1.), "{of}: dragged by {by:?}");
            assert_eq!(chat_offset(&wb, 1, cx), y);

            click(cx, point(track.right() - px(4.), track.center().y));
            advance_chats(cx, 1.);
            assert!(left(cx) > start.left() + px(31.), "{of}: a page on");

            let x = left(cx);
            cx.simulate_event(notch(over, point(0., 1.)));
            assert!(chat_offset(&wb, 1, cx) > y, "{of}: the chat goes up");
            assert_eq!(left(cx), x, "{of}: the block stays");
        }
    }
}

#[gpui::test]
fn a_wide_file_scrolls_sideways_and_what_wraps_has_no_bar(cx: &mut TestAppContext) {
    for body in bodies() {
        let wide = matches!(body, Body::Code { .. });
        let mut scene = fixtures::load("canvas-1").unwrap();
        scene.windows.iter_mut().find(|w| w.id == 1).unwrap().body = body;
        let (wb, cx) = open(scene, cx);
        cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
        advance_chats(cx, 1.);
        assert!(cx.debug_bounds("cwsb-v-1-thumb").is_some());
        let bar = cx.debug_bounds("cwsb-h-1-thumb");
        assert_eq!(bar.is_some(), wide);
        let Some(bar) = bar else { continue };
        let at = over(&wb, 1, cx);
        let shows = |cx: &mut VisualTestContext| {
            wb.read_with(cx, |t, cx| t.windows[&1].read(cx).shown_thumbs().count()) > 0
        };
        let none = gpui::Modifiers::default();
        cx.simulate_mouse_move(point(px(2.), px(2.)), None, none);
        advance_chats(cx, 2.);
        assert!(!shows(cx), "nobody is there: no bar");
        cx.simulate_mouse_move(at, None, none);
        draw(cx);
        assert!(shows(cx), "the pointer over the file shows it");
        advance_chats(cx, 3.);
        assert!(shows(cx), "as long as it is there");
        cx.simulate_mouse_move(point(px(2.), px(2.)), None, none);
        advance_chats(cx, 0.5);
        assert!(shows(cx), "time to reach the bar below the edge");
        advance_chats(cx, 2.);
        assert!(!shows(cx), "then it goes");
        let y = chat_offset(&wb, 1, cx);
        cx.simulate_event(notch(at, point(-1., 0.)));
        assert!(cx.debug_bounds("cwsb-h-1-thumb").unwrap().left() > bar.left());
        assert_eq!(chat_offset(&wb, 1, cx), y);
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
            hunks: crate::canvas::scene::Hunks::Count(0),
        },
    ]
}
