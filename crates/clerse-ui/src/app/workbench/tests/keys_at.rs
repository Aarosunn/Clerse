//! The window with the colour is the one whose text field has the keys (R19, R27, F43): real
//! presses, then what is typed.
use super::side::settle;
use super::*;
use crate::canvas::views_window::ViewsWin;
use crate::chat::side::side_win;
use crate::state::side_windows::{SideKey, SideKind};
use crate::viewer::view_win;
use clerse_protocol::{ShellStatus, ViewItem, ViewKind};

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

/// A press in window `id`, `up` px above its lower edge.
fn into_window(cx: &mut VisualTestContext, id: WinId, up: f32) {
    let b = cx.debug_bounds(sel(format!("win-{id}"))).expect("drawn");
    click(cx, gpui::point(b.center().x, b.bottom() - px(up)));
    draw(cx);
}

/// What the chat's window shows: whether its head and send button have the colour.
fn chat_has_colour(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> bool {
    draw(cx);
    wb.read_with(cx, |t, cx| {
        let w = t.windows[&1].read(cx);
        w.selected && !w.muted
    })
}

fn views(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<ViewsWin> {
    draw(cx);
    wb.read_with(cx, |t, _| {
        let mut tiled = t.scene.sections.iter().filter_map(|s| s.tiled.as_ref());
        tiled.next().unwrap().views.clone()
    })
}

fn note_says(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
    wb.read_with(cx, |t, cx| t.windows[&view_win(3)].read(cx).note_text(cx))
        .unwrap()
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
    assert!(!chat_has_colour(&wb, cx) && views(&wb, cx)[0].sel);
    // Beside the text, in the page's own margin, too.
    into_box(&wb, cx);
    let b = cx
        .debug_bounds(sel(format!("win-{}", view_win(3))))
        .unwrap();
    click(cx, gpui::point(b.left() + px(6.), b.center().y));
    cx.simulate_input("s");
    assert_eq!(
        (note_says(&wb, cx).len(), box_text(&wb, cx)),
        (5, "chat".into())
    );
}

/// The colour goes with the keys from the note to the box and back, whichever part is pressed.
#[gpui::test]
fn a_note_and_the_box_pass_the_colour(cx: &mut TestAppContext) {
    let (wb, cx) = beside_a_note(cx);
    assert!(chat_has_colour(&wb, cx) && !views(&wb, cx)[0].sel);
    let editor = wb.read_with(cx, |t, cx| t.windows[&view_win(3)].read(cx).note_focus(cx));
    let b = cx
        .debug_bounds(sel(format!("win-{}", view_win(3))))
        .unwrap();
    click(cx, gpui::point(b.center().x, b.top() + px(60.)));
    draw(cx);
    assert!(cx.update(|w, _| editor.unwrap().is_focused(w)));
    assert!(!chat_has_colour(&wb, cx) && views(&wb, cx)[0].sel);
    into_box(&wb, cx);
    assert!(chat_has_colour(&wb, cx) && !views(&wb, cx)[0].sel);
    cx.simulate_input("ty");
    assert_eq!(box_text(&wb, cx).len(), 6);
    // The chat's messages take the colour: the note does not go on taking the words.
    into_window(cx, view_win(3), 20.);
    wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Select(1), w, cx));
    draw(cx);
    assert!(chat_has_colour(&wb, cx));
    assert!(!cx.update(|w, app| wb.read(app).note_focused(w, app)));
}

/// A note that stands free has no Views window: with the keys in it the chat has no colour.
#[gpui::test]
fn a_free_note_takes_the_colour_from_the_chat(cx: &mut TestAppContext) {
    let (wb, cx) = beside_a_note(cx);
    super::windows::stand_free(&wb, cx, view_win(3), 100., 700.);
    settle(&wb, cx);
    assert!(chat_has_colour(&wb, cx));
    let r = rect_of(&wb, cx, view_win(3));
    wb.update(cx, |t, cx| {
        t.camera.pan.x = 300. - r.x * t.camera.zoom;
        t.camera.pan.y = 300. - r.y * t.camera.zoom;
        cx.notify();
    });
    draw(cx);
    into_window(cx, view_win(3), 40.);
    cx.simulate_input("free");
    assert_eq!(note_says(&wb, cx), "free");
    assert!(!chat_has_colour(&wb, cx));
    wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Select(1), w, cx));
    draw(cx);
    assert!(chat_has_colour(&wb, cx));
    assert!(!cx.update(|w, app| wb.read(app).note_focused(w, app)));
}

/// R19: with a shell's window active, a press into the box brings the colour with the keys; a
/// press on the shell's window takes both.
#[gpui::test]
fn a_shell_window_and_the_box_pass_the_colour(cx: &mut TestAppContext) {
    let shells = vec![crate::chat::shells::tests::shell(3, ShellStatus::Running)];
    let (wb, cx) = super::shells::open_with(shells, cx);
    cx.update(|w, _| w.activate_window());
    let key = SideKey {
        kind: SideKind::Shells,
        owner: 1,
    };
    wb.update(cx, |t, cx| t.open_side(key, 3, cx));
    settle(&wb, cx);
    let lit = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let mut heads = t.scene.windows.iter().filter_map(|w| w.side.head.as_ref());
            heads.next().unwrap().lit
        })
    };
    assert!(!chat_has_colour(&wb, cx) && lit(cx));
    into_box(&wb, cx);
    cx.simulate_input("to chat");
    assert_eq!(box_text(&wb, cx), "to chat");
    assert!(chat_has_colour(&wb, cx) && !lit(cx));
    into_window(cx, side_win(SideKind::Shells, 3), 40.);
    assert!(!chat_has_colour(&wb, cx) && lit(cx));
    cx.simulate_input("x");
    assert_eq!(box_text(&wb, cx), "to chat", "the box is not active");
}

/// F43: after a Views window's `+`, a press into the box.
#[gpui::test]
fn the_box_takes_the_colour_after_the_plus_of_a_views_window(cx: &mut TestAppContext) {
    let (wb, cx) = beside_a_note(cx);
    wb.update_in(cx, |t, w, cx| {
        t.views_hit((1, 1), clerse_theme::components::ViewsWinHit::Add, w, cx)
    });
    settle(&wb, cx);
    assert!(!chat_has_colour(&wb, cx));
    into_box(&wb, cx);
    // The first press closes the list; the box has the keys after one of the two.
    into_box(&wb, cx);
    cx.simulate_input("ty");
    assert_eq!(box_text(&wb, cx).len(), 6);
    assert!(chat_has_colour(&wb, cx) && !views(&wb, cx)[0].sel);
}

/// The field a message is edited in is the chat's: it passes the colour like the box.
#[gpui::test]
fn the_field_of_an_edited_message_passes_the_colour(cx: &mut TestAppContext) {
    let (wb, cx) = beside_a_note(cx);
    into_window(cx, view_win(3), 20.);
    assert!(!chat_has_colour(&wb, cx));
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.nodes[0].content.text = "asked".into();
        l.dirty = true;
    });
    draw(cx);
    wb.update_in(cx, |t, w, cx| t.start_msg_edit(1, 0, w, cx));
    settle(&wb, cx);
    let editing =
        |cx: &mut VisualTestContext| cx.update(|w, app| wb.read(app).msg_edit_focused(w, app));
    assert!(wb.read_with(cx, |t, _| t.msg_edit.is_some()));
    assert_eq!((editing(cx), chat_has_colour(&wb, cx)), (true, true));
    into_window(cx, view_win(3), 20.);
    assert!(!editing(cx) && !chat_has_colour(&wb, cx));
    // Back by a press on its words.
    let form = cx.debug_bounds("edit-form").unwrap();
    click(cx, gpui::point(form.left() + px(20.), form.top() + px(14.)));
    settle(&wb, cx);
    assert!(editing(cx) && chat_has_colour(&wb, cx));
}
