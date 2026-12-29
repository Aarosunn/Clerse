use super::stream::{grows_as_one, marks, mixed_reply, wheel};
use super::*;

/// Here the next `f32` is 1/8 px away.
const TALL: f32 = 1_100_003.3;

fn open_chat<'a>(
    cx: &'a mut TestAppContext,
    last: &str,
    (zoom, scale): (f32, f32),
    width: f32,
) -> (Entity<Workbench>, &'a mut VisualTestContext) {
    clerse_theme::motion::desktop_asks(true);
    cx.update(crate::app::bind_keys);
    let mut m = live_model();
    let nodes: Vec<_> = (0..120)
        .map(|i| {
            let role = [Role::User, Role::Assistant][i as usize % 2];
            let mut n = node(i + 1, (i > 0).then_some(i), role);
            n.content.text = match i {
                119 => last.to_owned(),
                _ => format!(
                    "Of {i}, {}",
                    "some more words. ".repeat(i as usize * 7 % 61)
                ),
            };
            n
        })
        .collect();
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.simulate_scale(scale);
    cx.simulate_resize(gpui::size(px(width), px(1000.)));
    super::sections::settle(&wb, cx);
    click_on(cx, "win-max-frame-1");
    wb.update(cx, |t, cx| t.set_zoom(zoom, point(300., 200.), cx));
    advance_chats(cx, 1.);
    (wb, cx)
}

fn code(lines: usize) -> String {
    let lines: String = (0..lines).map(|i| format!("let x{i} = {i};\n")).collect();
    format!("```\n{lines}```")
}

fn picture(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<(f32, String)> {
    marks(wb, cx).marks
}

#[gpui::test]
fn a_tall_chat_stands_still_and_comes_to_rest(cx: &mut TestAppContext) {
    let looks = [
        ((1., 1.), 1600.),
        ((0.83, 1.), 1100.),
        ((1.17, 1.25), 1600.),
        ((1.4, 1.5), 1900.),
        ((0.77, 2.), 1300.),
    ];
    let last = format!("{}\n\n{}", code(300), mixed_reply(1));
    for (look, width) in looks {
        let (wb, cx) = open_chat(cx, &last, look, width);
        let chat = wb.read_with(cx, |t, _| t.windows[&1].clone());
        let offset = |cx: &mut VisualTestContext| chat.read_with(cx, |c, _| c.scroll.offset().y);
        let counts = |cx: &mut VisualTestContext| cx.update(|w, _| w.draw_counters());
        let set_first = |h: f32, cx: &mut VisualTestContext| {
            chat.update(cx, |chat, cx| {
                chat.first_row_is(h);
                cx.notify();
            });
            cx.next_frame();
        };
        for up in [0., 233.4] {
            let of = format!("zoom and scale {look:?}, {width} px wide, {up} px up");
            set_first(TALL, cx);
            if up > 0. {
                wheel(cx, up);
            }
            advance_chats(cx, 1.);
            let first = picture(&wb, cx);
            assert!(first.len() > 10, "{of}: {} boxes", first.len());
            assert!(offset(cx) < px(-TALL), "{of}: {:?}", offset(cx));
            for more in 1..25 {
                let was = offset(cx);
                set_first(TALL + more as f32 * 159.04, cx);
                assert!(offset(cx) < was - px(100.), "{of}: {more}");
                assert_eq!(picture(&wb, cx), first, "{of}: {more}");
            }
            for _ in 0..90 {
                cx.next_frame();
            }
            let at = offset(cx);
            let before = counts(cx);
            for _ in 0..90 {
                cx.next_frame();
            }
            let after = counts(cx);
            let drawn = (after.layouts - before.layouts, after.views - before.views);
            assert_eq!(drawn, (0, 0), "{of}: it rests");
            assert_eq!((offset(cx), picture(&wb, cx)), (at, first), "{of}");
        }
    }
}

#[gpui::test]
fn a_tall_chat_moves_as_one_while_its_reply_grows(cx: &mut TestAppContext) {
    for (zoom, scale) in [(1., 1.), (1.17, 1.25)] {
        grows_as_one(cx, zoom, scale, Some(TALL));
    }
}

#[gpui::test]
fn an_empty_new_chat_draws_only_its_mark_again(cx: &mut TestAppContext) {
    clerse_theme::motion::desktop_asks(false);
    let (wb, cx) = super::sections::open_new_chat(cx);
    wb.update(cx, |_, cx| cx.notify());
    let counts = |cx: &mut VisualTestContext| cx.update(|w, _| w.draw_counters());
    for _ in 0..180 {
        cx.next_frame();
    }
    let was = counts(cx);
    for _ in 0..60 {
        cx.next_frame();
    }
    let now = counts(cx);
    assert_eq!(now.draws - was.draws, 60, "it moves");
    let again = (
        now.views - was.views,
        now.layouts - was.layouts,
        now.shapes - was.shapes,
    );
    assert_eq!(again, (0, 0, 0), "views, layouts, shaped lines");
}

#[gpui::test]
fn the_mark_of_a_new_chat_rests_where_nobody_sees_it(cx: &mut TestAppContext) {
    clerse_theme::motion::desktop_asks(false);
    let (wb, cx) = super::sections::open_new_chat(cx);
    let draws = |cx: &mut VisualTestContext| {
        cx.simulate_mouse_move(point(px(5.), px(5.)), None, gpui::Modifiers::default());
        wb.update(cx, |_, cx| cx.notify());
        for _ in 0..180 {
            cx.next_frame();
        }
        let was = cx.update(|w, _| w.draw_counters().draws);
        for _ in 0..60 {
            cx.next_frame();
        }
        cx.update(|w, _| w.draw_counters().draws) - was
    };
    assert_eq!(draws(cx), 60, "it moves");
    super::clear::show_view(&wb, cx, View::Menu);
    assert_eq!(draws(cx), 0, "the Hub lies over it");
    super::clear::show_view(&wb, cx, View::Canvas);
    assert_eq!(draws(cx), 60, "it moves again");
    wb.update(cx, |t, cx| t.pan_by(9000., 0., cx));
    assert_eq!(draws(cx), 0, "it is off the screen");
    wb.update(cx, |t, cx| t.pan_by(-9000., 0., cx));
    assert_eq!(draws(cx), 60);
}

#[gpui::test]
fn the_mark_of_a_new_chat_rests_once_nobody_touches_the_window(cx: &mut TestAppContext) {
    clerse_theme::motion::desktop_asks(false);
    let (wb, cx) = super::sections::open_new_chat(cx);
    wb.update(cx, |_, cx| cx.notify());
    let frames = |n: u32, cx: &mut VisualTestContext| {
        let was = cx.update(|w, _| w.draw_counters().draws);
        for _ in 0..n {
            cx.next_frame();
        }
        cx.update(|w, _| w.draw_counters().draws) - was
    };
    frames(180, cx);
    assert_eq!(frames(60, cx), 60, "it moves");
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(10));
    frames(600, cx);
    let rests = cx.scene();
    assert_eq!(frames(600, cx), 0, "it rests");
    for _ in 0..8 {
        let was = cx.update(|w, _| w.draw_counters().draws);
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(15));
        wb.update(cx, |_, cx| cx.notify());
        frames(60, cx);
        let drawn = cx.update(|w, _| w.draw_counters().draws) - was;
        assert_eq!(drawn, 1, "a repaint for the ages is one frame");
        assert_eq!(cx.scene(), rests, "and does not move it");
    }
    cx.simulate_mouse_move(point(px(5.), px(5.)), None, gpui::Modifiers::default());
    frames(180, cx);
    assert_eq!(frames(60, cx), 60, "it moves again");
    assert_ne!(cx.scene(), rests);
}
