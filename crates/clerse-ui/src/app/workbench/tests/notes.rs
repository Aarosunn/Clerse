use super::*;
use clerse_protocol::{ViewKind, ViewTab};

fn note_tab(text: &str) -> ViewTab {
    ViewTab {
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

/// A live canvas with an empty note View (id 3) on screen, its editor focused by a click, and
/// the workbench clock pinned.
fn focused_note(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    view_answer(&wb, cx, a_view(3, vec![note_tab("")]));
    let id = crate::viewer::view_win(3);
    let r = rect_of(&wb, cx, id);
    wb.update(cx, |t, _| {
        t.glide = None;
        t.frozen_ms = Some(1000.);
        t.camera.pan.x = 400. - r.x * t.camera.zoom;
        t.camera.pan.y = 200. - r.y * t.camera.zoom;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    // Focus listeners (the editor's blur) only run in an active window.
    cx.update(|w, _| w.activate_window());
    click_on(cx, "note-editor");
    // The frame after the focus change is the one that has the editor's input handler.
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    sent(&wb, cx);
    (wb, cx)
}

fn saved_text(calls: &[Call]) -> Vec<(Option<String>, String)> {
    calls
        .iter()
        .filter_map(|c| match c {
            Call::ViewUpdate {
                tabs: Some(tabs), ..
            } => Some((tabs[0].text.clone(), tabs[0].title.clone())),
            _ => None,
        })
        .collect()
}

/// Wiring: a click focuses the note's editor, typed text reaches it, and it goes to the daemon
/// once after the quiet moment, with the tab named after the first line.
#[gpui::test]
fn typing_into_a_note_tab_saves_its_text_once_after_a_quiet_moment(cx: &mut TestAppContext) {
    let (wb, cx) = focused_note(cx);
    cx.simulate_input("retry idea");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("more");
    assert_eq!(sent(&wb, cx), vec![], "nothing per keystroke");
    wb.update(cx, |t, _| t.frozen_ms = Some(1600.));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    cx.run_until_parked();
    assert_eq!(
        saved_text(&sent(&wb, cx)),
        vec![(Some("retry idea\nmore".into()), "retry idea".into())]
    );
}

/// Wiring: Escape takes focus off the editor, which saves what is waiting without the delay.
#[gpui::test]
fn leaving_a_note_saves_it_at_once(cx: &mut TestAppContext) {
    let (wb, cx) = focused_note(cx);
    cx.simulate_input("hi");
    assert_eq!(sent(&wb, cx), vec![]);
    cx.simulate_keystrokes("escape");
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert_eq!(
        saved_text(&sent(&wb, cx)),
        vec![(Some("hi".into()), "hi".into())]
    );
}

/// Artifact `vwNewNote`: a note made empty from the Add menu takes the keyboard at once.
#[gpui::test]
fn a_new_empty_note_from_the_add_menu_takes_the_keyboard(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    wb.update(cx, |t, _| t.live_mut().unwrap().model.select(Some(2)));
    click_on(cx, "rail-New");
    click_on(cx, "add-row-1");
    let calls = sent(&wb, cx);
    let Some(Call::ViewCreate { tabs, .. }) = calls.first() else {
        panic!("{calls:?}")
    };
    view_answer(&wb, cx, a_view(3, tabs.clone()));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert!(cx.update(|w, app| wb.read(app).note_focused(w, app)));
}

/// F1: clicking a rail button while a Working Note is focused blurs the note, flushes its draft,
/// and lets keys reach the opened sheet instead of typing into the hidden note.
#[gpui::test]
fn rail_click_blurs_focused_note_and_saves_it(cx: &mut TestAppContext) {
    let (wb, cx) = focused_note(cx);
    cx.simulate_input("draft");
    assert_eq!(sent(&wb, cx), vec![]);

    click_on(cx, "rail-Keys");
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();

    assert!(
        !cx.update(|w, app| wb.read(app).note_focused(w, app)),
        "clicking rail `?` must blur the focused note editor"
    );
    assert!(
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.help),
        "rail `?` should open the keys sheet"
    );
    assert_eq!(
        saved_text(&sent(&wb, cx)),
        vec![(Some("draft".into()), "draft".into())],
        "blurring the note on rail click must flush unsaved text"
    );
}

/// F3: Shift-clicking inside a Working Note extends its selection instead of starting a canvas pan.
#[gpui::test]
fn shift_click_in_note_does_not_pan_canvas(cx: &mut TestAppContext) {
    let (wb, cx) = focused_note(cx);
    cx.simulate_input("hello world");
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();

    let bounds = cx.debug_bounds("note-editor").expect("note-editor bounds");
    let pan_before = wb.read_with(cx, |t, _| t.camera.pan);
    let p = gpui::point(bounds.left() + px(4.), bounds.top() + px(8.));
    cx.simulate_mouse_down(p, gpui::MouseButton::Left, gpui::Modifiers::shift());
    cx.simulate_mouse_move(
        gpui::point(p.x + px(80.), p.y + px(40.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::shift(),
    );
    cx.simulate_mouse_up(
        gpui::point(p.x + px(80.), p.y + px(40.)),
        gpui::MouseButton::Left,
        gpui::Modifiers::shift(),
    );
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();

    let pan_after = wb.read_with(cx, |t, _| t.camera.pan);
    assert_eq!(
        pan_after, pan_before,
        "Shift-click/drag inside a note editor must not pan the canvas"
    );
}
