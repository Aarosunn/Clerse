use super::*;
use clerse_protocol::{ViewItem, ViewKind};

fn note_item(text: &str) -> ViewItem {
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

/// A live canvas with an empty note View (id 3) on screen, its editor focused by a click, and
/// the workbench clock pinned.
fn focused_note(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    view_answer(&wb, cx, a_view(3, note_item("")));
    let id = crate::viewer::view_win(3);
    let r = rect_of(&wb, cx, id);
    wb.update(cx, |t, _| {
        t.glide = None;
        t.frozen_ms = Some(1000.);
        t.camera.pan.x = 400. - r.x * t.camera.zoom;
        t.camera.pan.y = 200. - r.y * t.camera.zoom;
    });
    draw(cx);
    // Focus listeners (the editor's blur) only run in an active window.
    cx.update(|w, _| w.activate_window());
    click_on(cx, "note-editor");
    // The frame after the focus change is the one that has the editor's input handler.
    draw(cx);
    sent(&wb, cx);
    (wb, cx)
}

fn saved_text(calls: &[Call]) -> Vec<(Option<String>, String)> {
    calls
        .iter()
        .filter_map(|c| match c {
            Call::ViewUpdate {
                item: Some(item), ..
            } => Some((item.text.clone(), item.title.clone())),
            _ => None,
        })
        .collect()
}

/// Wiring: a click focuses the note's editor, typed text reaches it, and it goes to the daemon
/// once after the quiet moment, with the card named after the first line.
#[gpui::test]
fn typing_into_a_note_saves_its_text_once_after_a_quiet_moment(cx: &mut TestAppContext) {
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
    draw(cx);
    assert_eq!(
        saved_text(&sent(&wb, cx)),
        vec![(Some("hi".into()), "hi".into())]
    );
}

/// Artifact `vwNewNote`: a note made empty from a menu (the composer's New note) takes the
/// keyboard at once.
#[gpui::test]
fn a_new_empty_note_from_a_menu_takes_the_keyboard(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    wb.update(cx, |t, _| t.live_mut().unwrap().model.select(Some(2)));
    cx.update(|w, app| wb.update(app, |t, cx| t.add_view(w, cx, crate::viewer::note_view)));
    let calls = sent(&wb, cx);
    let Some(made @ Call::ViewCreate { item, .. }) = calls.first() else {
        panic!("{calls:?}")
    };
    view_made(&wb, cx, made, a_view(3, item.clone()));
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
    draw(cx);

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
    draw(cx);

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
    draw(cx);

    let pan_after = wb.read_with(cx, |t, _| t.camera.pan);
    assert_eq!(
        pan_after, pan_before,
        "Shift-click/drag inside a note editor must not pan the canvas"
    );
}

/// F4(1): if the debounce timer wakes slightly early, it reschedules until the edit is due.
#[gpui::test]
fn early_timer_wake_reschedules_until_note_is_saved(cx: &mut TestAppContext) {
    let (wb, cx) = focused_note(cx);
    cx.simulate_input("early wake");
    // Timer wakes after 500ms, but frozen_ms is 1ms shy of 1500.
    wb.update(cx, |t, _| t.frozen_ms = Some(1499.));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    cx.run_until_parked();
    assert_eq!(saved_text(&sent(&wb, cx)), vec![]);

    // 1ms later, the rescheduled timer fires and saves the note.
    wb.update(cx, |t, _| t.frozen_ms = Some(1500.));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(1));
    cx.run_until_parked();
    assert_eq!(
        saved_text(&sent(&wb, cx)),
        vec![(Some("early wake".into()), "early wake".into())]
    );
}

/// F4(2): closing a View before the 500ms debounce flushes its pending note edit first.
#[gpui::test]
fn closing_view_flushes_pending_note_before_closing(cx: &mut TestAppContext) {
    let (wb, cx) = focused_note(cx);
    cx.simulate_input("keep me");
    assert_eq!(sent(&wb, cx), vec![]);

    let win = crate::viewer::view_win(3);
    wb.update(cx, |t, cx| t.close_view(win, cx));
    cx.run_until_parked();

    let calls = sent(&wb, cx);
    assert_eq!(
        saved_text(&calls),
        vec![(Some("keep me".into()), "keep me".into())],
        "close_view must flush pending note edits"
    );
    assert!(
        calls.iter().any(|c| matches!(
            c,
            Call::ViewUpdate {
                view_id: 3,
                state: Some(clerse_protocol::ViewState::Closed),
                ..
            }
        )),
        "close_view must still close the View"
    );
}

/// A pending note edit goes out before any key that may change the Views (`u` undoes a close or
/// a replace, which would leave the edit on a card that changed under it).
#[gpui::test]
fn a_canvas_key_flushes_pending_note_edits_first(cx: &mut TestAppContext) {
    let (wb, cx) = focused_note(cx);
    cx.simulate_input("keep me");
    assert_eq!(sent(&wb, cx), vec![]);
    wb.update_in(cx, |t, w, cx| t.model_key("u", false, w, cx));
    assert_eq!(
        saved_text(&sent(&wb, cx)),
        vec![(Some("keep me".into()), "keep me".into())]
    );
}

/// Picking a project (it replaces the Views) flushes pending note edits first.
#[gpui::test]
fn picking_a_project_flushes_pending_note_edits(cx: &mut TestAppContext) {
    let (wb, cx) = focused_note(cx);
    cx.simulate_input("keep me");
    sent(&wb, cx);
    wb.update_in(cx, |t, w, cx| {
        t.folder_picker = || Ok(None);
        t.pick_project(w, cx)
    });
    assert_eq!(
        saved_text(&sent(&wb, cx)),
        vec![(Some("keep me".into()), "keep me".into())]
    );
}

/// F4(3): two pending notes in two Views flush as one `view.update` each, oldest View first.
#[gpui::test]
fn flushing_two_pending_notes_sends_one_update_per_view(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    view_answer(&wb, cx, a_view(3, note_item("old3")));
    view_answer(&wb, cx, a_view(4, note_item("old4")));
    wb.update(cx, |t, cx| {
        t.frozen_ms = Some(1000.);
        t.note_saves.edit(4, "new4".into(), 1000);
        t.note_saves.edit(3, "new3".into(), 1000);
        t.flush_note_saves(cx);
    });
    let calls = sent(&wb, cx);
    let updates: Vec<_> = calls
        .iter()
        .filter_map(|c| match c {
            Call::ViewUpdate {
                view_id,
                item: Some(item),
                ..
            } => Some((*view_id, item.text.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(
        updates,
        [(3, Some("new3".into())), (4, Some("new4".into()))],
        "{calls:?}"
    );
}

/// V24: a note's box grows with what is typed, past the card's own height (the card scrolls).
#[gpui::test]
fn a_notes_box_grows_with_its_text(cx: &mut TestAppContext) {
    let (_wb, cx) = focused_note(cx);
    // Empty, it is as high as the card already.
    let empty = cx.debug_bounds("note-editor").unwrap().size.height;
    for _ in 0..90 {
        cx.simulate_keystrokes("enter");
    }
    cx.run_until_parked();
    let full = cx.debug_bounds("note-editor").unwrap().size.height;
    assert!(full > empty * 2., "{empty:?} -> {full:?}");
}

fn list_views(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    views: Vec<clerse_protocol::View>,
) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let next =
                (l.model).on_response(&Call::ViewList { project_id: 1 }, Ok(json!(views.clone())));
            l.send_all(next);
        })
    });
    draw(cx);
}

/// The window is closed before the quiet moment is over, and the daemon has not got the text.
#[gpui::test]
fn the_last_words_in_a_note_are_there_in_the_next_app(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("unsent");
    let (wb, cx) = focused_note(cx);
    wb.update_in(cx, |t, w, cx| t.keep_unsent_in(root.clone(), w, cx));
    cx.simulate_input("last words");
    drop(wb);
    cx.update(|w, _| w.remove_window());
    cx.run_until_parked();

    let (wb, cx) = open_live(cx);
    wb.update_in(cx, |t, w, cx| t.keep_unsent_in(root.clone(), w, cx));
    list_views(&wb, cx, vec![a_view(3, note_item(""))]);
    let text = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let v = &t.live_ref().unwrap().model.views[0];
            v.item.text.clone().unwrap()
        })
    };
    // The thread that reads is a real one.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while text(cx).is_empty() && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(10));
        draw(cx);
    }
    assert_eq!(text(cx), "last words");
    assert_eq!(
        saved_text(&sent(&wb, cx)),
        vec![(Some("last words".into()), "last words".into())]
    );
}

/// M4: a note's save goes out: the kept file has that text at once. The app can end without a word, and
/// the next one would take a text it does not know for another window's.
#[gpui::test]
fn a_saved_note_is_in_the_kept_file_at_once(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("unsent");
    let (wb, cx) = focused_note(cx);
    wb.update_in(cx, |t, w, cx| t.keep_unsent_in(root.clone(), w, cx));
    cx.simulate_input("abcd");
    wb.update(cx, |t, _| t.frozen_ms = Some(1600.));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    cx.run_until_parked();
    assert_eq!(saved_text(&sent(&wb, cx)).len(), 1);
    let kept = || {
        let apps = std::fs::read_dir(&root).into_iter().flatten().flatten();
        apps.filter_map(|d| std::fs::read_to_string(d.path().join("unsent.json")).ok())
            .collect::<String>()
    };
    // The thread that writes is a real one.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !kept().contains("abcd") && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(kept().contains("abcd"), "{}", kept());
}

/// A note with the keyboard in it, at rest, shows what another window wrote: else the next key
/// would write over it.
#[gpui::test]
fn a_note_at_rest_follows_another_window(cx: &mut TestAppContext) {
    let (wb, cx) = focused_note(cx);
    view_answer(&wb, cx, a_view(3, note_item("theirs")));
    draw(cx);
    let text = wb.read_with(cx, |t, cx| {
        let w = &t.windows[&crate::viewer::view_win(3)];
        w.read(cx).note_text(cx)
    });
    assert_eq!(text.as_deref(), Some("theirs"));
}
