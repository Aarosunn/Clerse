//! The window with the colour is the one whose text field has the keys (R19, R27, F43): real
//! presses, then what is typed.
use super::side::settle;
use super::*;
use crate::viewer::view_win;
use clerse_protocol::{ViewItem, ViewKind};

fn note(text: &str) -> ViewItem {
    ViewItem {
        kind: ViewKind::Note,
        title: "note".into(),
        node_id: None,
        tool_use_id: None,
        path: None,
        text: Some(text.into()),
        media_type: None,
        data: None,
    }
}

/// The chat with an empty note (View 3) beside it, all on screen, words in the chat's box.
fn beside_a_note(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(2400.), px(1100.)));
    wb.update(cx, |t, _| t.live_mut().unwrap().model.select(Some(2)));
    view_answer(&wb, cx, a_view(3, note("")));
    cx.update(|w, _| w.activate_window());
    settle(&wb, cx);
    into_box(&wb, cx);
    cx.simulate_input("chat");
    assert_eq!(box_text(&wb, cx), "chat");
    (wb, cx)
}

/// A press on the text of the chat's box.
fn into_box(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    let input = wb.read_with(cx, |t, _| t.input.clone());
    let at = cx.update(|w, app| input.read(app).on_screen(w).center());
    click(cx, at);
    draw(cx);
}

fn note_says(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
    wb.read_with(cx, |t, cx| t.windows[&view_win(3)].read(cx).note_text(cx))
        .unwrap()
}

/// A press in window `id`, `up` px above its lower edge.
fn into_window(cx: &mut VisualTestContext, id: WinId, up: f32) {
    let b = cx.debug_bounds(sel(format!("win-{id}"))).expect("drawn");
    click(cx, gpui::point(b.center().x, b.bottom() - px(up)));
    draw(cx);
}

/// R27: the lower, empty part of a note is the note.
#[gpui::test]
fn a_press_low_in_a_note_puts_the_words_there(cx: &mut TestAppContext) {
    let (wb, cx) = beside_a_note(cx);
    into_window(cx, view_win(3), 20.);
    cx.simulate_input("idea");
    assert_eq!(
        (note_says(&wb, cx), box_text(&wb, cx)),
        ("idea".into(), "chat".into())
    );
    // Beside the text, in the page's own margin, too.
    into_box(&wb, cx);
    let b = cx.debug_bounds(sel(format!("win-{}", view_win(3)))).unwrap();
    click(cx, gpui::point(b.left() + px(6.), b.center().y));
    cx.simulate_input("s");
    assert_eq!(
        (note_says(&wb, cx).len(), box_text(&wb, cx)),
        (5, "chat".into())
    );
}
