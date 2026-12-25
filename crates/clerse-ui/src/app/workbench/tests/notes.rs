use super::*;
use clerse_protocol::{ViewItem, ViewKind};

pub(super) fn note_item(text: &str) -> ViewItem {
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
    cx.update(|w, _| w.activate_window());
    click_on(cx, "note-editor");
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

#[gpui::test]
fn early_timer_wake_reschedules_until_note_is_saved(cx: &mut TestAppContext) {
    let (wb, cx) = focused_note(cx);
    cx.simulate_input("early wake");
    wb.update(cx, |t, _| t.frozen_ms = Some(1499.));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    cx.run_until_parked();
    assert_eq!(saved_text(&sent(&wb, cx)), vec![]);

    wb.update(cx, |t, _| t.frozen_ms = Some(1500.));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(1));
    cx.run_until_parked();
    assert_eq!(
        saved_text(&sent(&wb, cx)),
        vec![(Some("early wake".into()), "early wake".into())]
    );
}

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

#[gpui::test]
fn picking_a_project_flushes_pending_note_edits(cx: &mut TestAppContext) {
    let (wb, cx) = focused_note(cx);
    cx.simulate_input("keep me");
    sent(&wb, cx);
    wb.update_in(cx, |t, w, cx| {
        t.folder_picker = || Ok(None);
        t.pick_project(w, cx);
    });
    assert_eq!(
        saved_text(&sent(&wb, cx)),
        vec![(Some("keep me".into()), "keep me".into())]
    );
}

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

#[gpui::test]
fn a_notes_box_grows_with_its_text(cx: &mut TestAppContext) {
    let (_wb, cx) = focused_note(cx);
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
        });
    });
    draw(cx);
}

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
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !kept().contains("abcd") && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(kept().contains("abcd"), "{}", kept());
}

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

fn saved_note(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = focused_note(cx);
    cx.simulate_input("ours");
    wb.update(cx, Workbench::flush_note_saves);
    draw(cx);
    assert_eq!(saved_text(&sent(&wb, cx)).len(), 1);
    (wb, cx)
}

fn note_shows(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
    wb.read_with(cx, |t, cx| {
        let w = &t.windows[&crate::viewer::view_win(3)];
        w.read(cx).note_text(cx).unwrap()
    })
}

fn told(l: &mut crate::chat::live::Live, text: &str) {
    l.model.apply(Event::ViewUpdated {
        view: a_view(3, note_item(text)),
    });
}

#[gpui::test]
fn a_note_saved_while_its_window_is_not_drawn_follows_another_window(cx: &mut TestAppContext) {
    let (wb, cx) = focused_note(cx);
    cx.simulate_input("ours");
    wb.update_in(cx, |t, w, cx| {
        t.flush_note_saves(cx);
        t.with_live(w, cx, |l| {
            told(l, "ours");
            told(l, "ours and theirs");
        });
    });
    draw(cx);
    assert_eq!(note_shows(&wb, cx), "ours and theirs");
    assert_eq!(saved_text(&sent(&wb, cx)).len(), 1);

    cx.simulate_input("!");
    wb.update(cx, Workbench::flush_note_saves);
    let saved = saved_text(&sent(&wb, cx));
    let [(Some(text), _)] = &saved[..] else {
        panic!("{saved:?}")
    };
    assert_eq!(text.replace('!', ""), "ours and theirs");
}

#[gpui::test]
fn words_typed_before_another_windows_text_is_shown_keep_that_text_too(cx: &mut TestAppContext) {
    let (wb, cx) = saved_note(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        told(l, "ours");
        told(l, "ours and theirs");
    });
    cx.simulate_input(" more");
    wb.update(cx, Workbench::flush_note_saves);
    let calls = sent(&wb, cx);
    let made: Vec<_> = (calls.iter())
        .filter_map(|c| match c {
            Call::ViewCreate { item, .. } => item.text.as_deref(),
            _ => None,
        })
        .collect();
    assert_eq!(made, ["ours and theirs"], "{calls:?}");
    assert_eq!(note_shows(&wb, cx), "ours more");
    assert_eq!(
        saved_text(&calls)[0].0.as_deref(),
        Some("ours more"),
        "{calls:?}"
    );
}

#[gpui::test]
fn ctrl_home_and_ctrl_end_go_to_the_ends_of_a_note(cx: &mut TestAppContext) {
    let (wb, cx) = focused_note(cx);
    to_the_ends_of_the_text(cx, |cx| note_shows(&wb, cx));
}
