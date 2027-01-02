use super::numbers::goes_to;
use super::swap::at;
use super::*;
use crate::app::workbench::GLIDES;

const LETTERS: &str = "abcdefgh";
const APART: f64 = 80.;

fn with_motion(
    cx: &mut TestAppContext,
    size: (f32, f32),
) -> (Entity<Workbench>, &mut VisualTestContext) {
    clerse_theme::motion::force_on();
    clerse_theme::motion::desktop_asks(false);
    GLIDES.set(false);
    let (wb, cx) = five(cx, size);
    look_at(&wb, cx, 1, 0.9);
    GLIDES.set(true);
    at(&wb, cx, 0.);
    (wb, cx)
}

fn types(wb: &Entity<Workbench>, cx: &mut VisualTestContext, text: &str, from: f64) {
    for (i, letter) in text.chars().enumerate() {
        at(wb, cx, from + APART * i as f64);
        cx.simulate_input(&letter.to_string());
    }
}

fn in_the_box(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> (Option<WinId>, String) {
    draw(cx);
    wb.read_with(cx, |t, cx| {
        (t.composer_win, t.input.read(cx).text().to_string())
    })
}

#[gpui::test]
fn letters_typed_right_after_a_number_all_stand_in_its_chat(cx: &mut TestAppContext) {
    for size in [LARGE, SMALL] {
        let (wb, cx) = with_motion(cx, size);
        let chats = PLUS.iter().zip(1..).cycle().skip(1).take(5);
        for (turn, (&(chat, _), number)) in chats.enumerate() {
            let start = 1000. * turn as f64;
            at(&wb, cx, start);
            goes_to(cx, number);
            types(&wb, cx, LETTERS, start);
            let want = (Some(chat as WinId), LETTERS.to_string());
            assert_eq!(in_the_box(&wb, cx), want, "{size:?}");
        }
    }
}

#[gpui::test]
fn letters_typed_on_the_way_stand_in_the_chat_chosen_then(cx: &mut TestAppContext) {
    let (wb, cx) = with_motion(cx, LARGE);
    goes_to(cx, 2);
    types(&wb, cx, "ab", 0.);
    goes_to(cx, 3);
    types(&wb, cx, "cd", 100.);
    assert_eq!(in_the_box(&wb, cx), (Some(30), "cd".into()));
    goes_to(cx, 2);
    assert_eq!(in_the_box(&wb, cx), (Some(20), "ab".into()));
}

#[gpui::test]
fn letters_typed_right_after_new_chat_all_stand_in_it(cx: &mut TestAppContext) {
    const NEW: NodeId = 60;
    let (wb, cx) = with_motion(cx, LARGE);
    goes_to(cx, 2);
    at(&wb, cx, 1000.);
    sent_all(&wb, cx);
    wb.update_in(cx, |t, w, cx| t.add_pick(0, w, cx));
    types(&wb, cx, "abc", 1000.);
    let calls = sent_all(&wb, cx);
    let made = (calls
        .iter()
        .find(|c| matches!(c, Call::BranchCreate { .. })))
    .expect("it is asked");
    let places = [(NEW, 0), (20, 1), (30, 2), (40, 3), (1, 4)];
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let chat = node(NEW, None, Role::User);
            l.model.on_response(made, Ok(json!(chat)));
        });
        let mut closed = said(50, None, Role::User, "a chat");
        closed.content.off_canvas = true;
        let events = [
            Event::NodeUpdated { node: closed },
            Event::CanvasChatsUpdated {
                canvas: list(&places),
            },
        ];
        t.hear(w, cx, events.map(|e| Incoming::msg(ServerMsg::event(e))));
    });
    types(&wb, cx, "defgh", 1300.);
    assert_eq!(in_the_box(&wb, cx), (Some(NEW as WinId), LETTERS.into()));
}

#[gpui::test]
fn a_chat_out_of_view_is_not_drawn_but_its_box_takes_the_letters(cx: &mut TestAppContext) {
    let (wb, cx) = five(cx, LARGE);
    goes_to(cx, 1);
    let drawn = |cx: &mut VisualTestContext| {
        draw(cx);
        PLUS.map(|(chat, _)| chat)
            .into_iter()
            .filter(|chat| cx.debug_bounds(sel(format!("win-{chat}"))).is_some())
            .collect::<Vec<_>>()
    };
    cx.simulate_input("ab");
    wb.update(cx, |t, cx| {
        t.camera.pan = point(-20000., -20000.);
        cx.notify();
    });
    assert_eq!(drawn(cx), [0; 0]);
    cx.simulate_input("cd");
    assert_eq!(in_the_box(&wb, cx), (Some(1), "abcd".into()));
    look_at(&wb, cx, 1, 0.9);
    assert_eq!(drawn(cx), [1]);
    cx.simulate_input("ef");
    assert_eq!(in_the_box(&wb, cx), (Some(1), "abcdef".into()));
}

fn caret_and_field(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
) -> (gpui::Bounds<Pixels>, gpui::Bounds<Pixels>) {
    use gpui::EntityInputHandler;
    draw(cx);
    let input = wb.read_with(cx, |t, _| t.input.clone());
    input.update_in(cx, |i, w, cx| {
        let at = i.caret()..i.caret();
        let caret = i.bounds_for_range(at, Default::default(), w, cx);
        (caret.expect("drawn"), i.bounds)
    })
}

fn out_of_view(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    wb.update(cx, |t, cx| t.pan_by(-20000., 0., cx));
    draw(cx);
}

fn a_long_draft() -> String {
    let lines = (1..=30).map(|n| format!("line {n}")).collect::<Vec<_>>();
    lines.join("\n")
}

fn stands_in_the_box(wb: &Entity<Workbench>, cx: &mut VisualTestContext, text: &str, caret: usize) {
    let input = wb.read_with(cx, |t, _| t.input.clone());
    input.update(cx, |i, _| i.fill_at(text.into(), caret));
}

#[gpui::test]
fn a_long_draft_comes_back_into_view_with_its_caret(cx: &mut TestAppContext) {
    let (wb, cx) = five(cx, LARGE);
    goes_to(cx, 1);
    let draft = a_long_draft();
    for (zoom, caret) in [(0.5, draft.len() / 2), (1.6, draft.len())] {
        stands_in_the_box(&wb, cx, &draft, caret);
        look_at(&wb, cx, 1, zoom);
        out_of_view(&wb, cx);
        cx.simulate_input("ab");
        look_at(&wb, cx, 1, zoom);
        let (caret, field) = caret_and_field(&wb, cx);
        assert!(
            field.top() - px(1.) <= caret.top() && caret.bottom() <= field.bottom() + px(1.),
            "{zoom}: {caret:?} in {field:?}"
        );
    }
}

#[gpui::test]
fn a_long_draft_scrolled_up_comes_back_into_view_as_it_was(cx: &mut TestAppContext) {
    let (wb, cx) = five(cx, LARGE);
    goes_to(cx, 1);
    let draft = a_long_draft();
    for (zoom, down) in [(0.5, 0.), (0.9, 0.), (1.6, 400.)] {
        let look_at_the_box = |cx: &mut VisualTestContext| {
            look_at(&wb, cx, 1, zoom);
            wb.update(cx, |t, cx| t.pan_by(0., -down, cx));
            draw(cx);
        };
        stands_in_the_box(&wb, cx, &draft, draft.len());
        look_at_the_box(cx);
        let over = cx.debug_bounds("note-field").expect("in view").center();
        cx.simulate_mouse_move(over, None, Modifiers::default());
        cx.simulate_event(gpui::ScrollEvent {
            position: over,
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(200. * zoom))),
            ..Default::default()
        });
        let below = |cx: &mut VisualTestContext| {
            let (caret, field) = caret_and_field(&wb, cx);
            f32::from(caret.top() - field.bottom())
        };
        let read = below(cx);
        assert!(read > 0., "{zoom}: scrolled up");
        out_of_view(&wb, cx);
        look_at_the_box(cx);
        let now = below(cx);
        assert!((now - read).abs() < 0.01, "{zoom}: {read} {now}");
    }
}

#[gpui::test]
fn no_button_of_a_box_out_of_view_stands_at_the_edge(cx: &mut TestAppContext) {
    let (wb, cx) = five(cx, LARGE);
    goes_to(cx, 1);
    let words = "a few plain words ".repeat(60);
    stands_in_the_box(&wb, cx, &words, words.len());
    look_at(&wb, cx, 1, 0.9);
    cx.simulate_keystrokes("ctrl-a");
    draw(cx);
    assert!(cx.debug_bounds("switch-math").is_some(), "in view");
    out_of_view(&wb, cx);
    assert_eq!(cx.debug_bounds("switch-math"), None);
}
