use super::unsent::{Heard, app, chat, finds, left, opens, opens_with};
use super::*;
use crate::state::unsent::Unsent;
use clerse_protocol::{NodeStatus, ViewItem, ViewKind, ViewState};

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
        versions: vec![],
        data_bytes: None,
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
    let _heard = Heard::keeping(&wb, cx, &root);
    cx.simulate_input("last words");
    drop(wb);
    cx.update(|w, _| w.remove_window());
    cx.run_until_parked();

    let (wb, cx) = open_live(cx);
    let mut heard = Heard::keeping(&wb, cx, &root);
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
        heard.pass_on(cx);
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
    let _heard = Heard::keeping(&wb, cx, &root);
    cx.simulate_input("abcd");
    wb.update(cx, |t, _| t.frozen_ms = Some(1600.));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    cx.run_until_parked();
    assert_eq!(saved_text(&sent(&wb, cx)).len(), 1);
    let kept = kept_when(&root, |texts| texts.contains("abcd"));
    assert!(kept.contains("abcd"), "{kept}");
}

fn kept_when(root: &std::path::Path, ready: impl Fn(&str) -> bool) -> String {
    let kept = || {
        let apps = std::fs::read_dir(root).into_iter().flatten().flatten();
        apps.filter_map(|d| std::fs::read_to_string(d.path().join("unsent.json")).ok())
            .collect::<String>()
    };
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !ready(&kept()) && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    kept()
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

fn linked_note(id: i64, text: &str) -> clerse_protocol::View {
    clerse_protocol::View {
        linked_id: Some(1),
        ..a_view(id, note_item(text))
    }
}

fn other_text_goes_out(node_id: Option<NodeId>, linked_id: Option<NodeId>) -> Call {
    Call::ViewCreate {
        project_id: 1,
        node_id,
        linked_id,
        state: ViewState::Open,
        item: ViewItem {
            title: "theirs".into(),
            ..note_item("theirs")
        },
    }
}

fn our_text_goes_out(view_id: i64) -> Call {
    Call::ViewUpdate {
        view_id,
        state: None,
        item: Some(ViewItem {
            title: "ours".into(),
            ..note_item("ours")
        }),
        linked_id: None,
        unlink: false,
        place: None,
        tile: false,
        seen: None,
    }
}

fn two_windows_wrote_on(
    note: clerse_protocol::View,
    beside: Vec<clerse_protocol::View>,
    cx: &mut TestAppContext,
) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    let mut views = beside;
    views.push(note.clone());
    list_views(&wb, cx, views);
    two_windows_write(&wb, cx, note);
    (wb, cx)
}

fn two_windows_write(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    note: clerse_protocol::View,
) {
    wb.update(cx, |t, cx| {
        t.note_saves.edit(note.id, "ours".into(), 0);
        t.flush_note_saves(cx);
        t.keep_unsent(cx);
    });
    assert_eq!(goes_out(wb, cx), [our_text_goes_out(note.id)]);
    let other = other_text_goes_out(note.node_id, note.linked_id);
    let view = clerse_protocol::View {
        item: note_item("theirs"),
        ..note
    };
    let theirs = ServerMsg::event(Event::ViewUpdated { view });
    incoming(wb, cx, Incoming::msg(theirs));
    assert_eq!(goes_out(wb, cx), [other]);
}

fn two_windows_wrote(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    two_windows_wrote_on(linked_note(3, ""), vec![], cx)
}

fn next_app(
    cx: &mut TestAppContext,
    nodes: Vec<clerse_protocol::Node>,
    all: Vec<Unsent>,
    views: Vec<clerse_protocol::View>,
) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = app(cx, nodes);
    finds(&wb, cx, all);
    assert_eq!(sent(&wb, cx), [], "the cards are not read yet");
    list_views(&wb, cx, views);
    draw(cx);
    (wb, cx)
}

fn next_app_on_disk<'a>(
    cx: &'a mut TestAppContext,
    root: &std::path::Path,
    views: Vec<clerse_protocol::View>,
) -> (Entity<Workbench>, &'a mut VisualTestContext) {
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    let mut heard = Heard::keeping(&wb, cx, root);
    assert!(cx.simulate_close(), "it has looked at what is on the disk");
    heard.pass_on(cx);
    draw(cx);
    sent(&wb, cx);
    list_views(&wb, cx, views);
    draw(cx);
    (wb, cx)
}

fn ends(wb: Entity<Workbench>, cx: &mut VisualTestContext, root: &std::path::Path) {
    assert!(cx.simulate_close());
    drop(wb);
    cx.update(|w, _| w.remove_window());
    cx.run_until_parked();
    for app in std::fs::read_dir(root).unwrap() {
        if let Ok(held) = std::fs::File::open(app.unwrap().path().join("lock")) {
            let (free, is_free) = std::sync::mpsc::channel();
            std::thread::spawn(move || free.send(held.lock().is_ok()));
            let ended = is_free.recv_timeout(std::time::Duration::from_secs(10));
            assert_eq!(ended, Ok(true), "the app that ended still holds its texts");
        }
    }
}

#[gpui::test]
fn another_windows_text_gets_its_own_note_from_the_next_app(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("unsent");
    let (wb, cx) = two_windows_wrote(cx);
    let _heard = Heard::keeping(&wb, cx, &root);
    incoming(&wb, cx, Incoming::Closed("it ended".into()));
    ends(wb, cx, &root);

    let on_disk = || vec![linked_note(3, "theirs")];
    let other = other_text_goes_out(Some(2), Some(1));
    let (wb, cx) = next_app_on_disk(cx, &root, on_disk());
    assert_eq!(goes_out(&wb, cx), [our_text_goes_out(3), other.clone()]);
    ends(wb, cx, &root);

    let (wb, cx) = next_app_on_disk(cx, &root, on_disk());
    assert_eq!(goes_out(&wb, cx), [our_text_goes_out(3), other.clone()]);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let made = json!(linked_note(4, "theirs"));
            l.model.on_response(&other, Ok(made));
            let saved = json!(linked_note(3, "ours"));
            l.model.on_response(&our_text_goes_out(3), Ok(saved));
        });
    });
    ends(wb, cx, &root);

    let (wb, cx) = next_app_on_disk(cx, &root, vec![linked_note(3, "ours")]);
    assert_eq!(goes_out(&wb, cx), []);
}

#[gpui::test]
fn a_promised_note_is_written_and_taken_off_without_a_key(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("unsent");
    let (wb, cx) = two_windows_wrote(cx);
    let _heard = Heard::keeping(&wb, cx, &root);
    wb.update_in(cx, |t, w, cx| {
        t._tasks.push(crate::chat::connection::run_ticker(w, cx));
    });
    let a_second_later = |cx: &mut VisualTestContext, promised: bool| {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
        let as_said = |texts: &str| texts.contains("other_text") == promised;
        let kept = kept_when(&root, as_said);
        assert!(as_said(&kept), "{kept}");
    };
    a_second_later(cx, true);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let made = json!(linked_note(4, "theirs"));
            let other = other_text_goes_out(Some(2), Some(1));
            l.model.on_response(&other, Ok(made));
        });
    });
    a_second_later(cx, false);
}

#[gpui::test]
fn another_windows_text_is_kept_though_ours_is_saved(cx: &mut TestAppContext) {
    let (wb, cx) = two_windows_wrote(cx);
    let saved = || linked_note(3, "ours");
    incoming(
        &wb,
        cx,
        Incoming::msg(ServerMsg::event(Event::ViewUpdated { view: saved() })),
    );
    let all = left(&wb, cx);
    assert_eq!(all.len(), 1, "{all:?}");
    opens(&wb, cx, 2);
    assert_eq!(left(&wb, cx), all, "another workspace is open");

    let (wb, cx) = next_app(cx, chat(NodeStatus::Done), all.clone(), vec![saved()]);
    assert_eq!(goes_out(&wb, cx), [other_text_goes_out(Some(2), Some(1))]);

    let there = vec![saved(), linked_note(4, "theirs")];
    let (wb, cx) = next_app(cx, chat(NodeStatus::Done), all, there);
    assert_eq!(goes_out(&wb, cx), [], "only the answer was lost");
    assert_eq!(left(&wb, cx), []);
}

#[gpui::test]
fn a_card_with_the_same_words_is_not_the_promised_note(cx: &mut TestAppContext) {
    let older = || linked_note(2, "theirs");
    let (wb, cx) = two_windows_wrote_on(linked_note(3, ""), vec![older()], cx);
    let all = left(&wb, cx);
    let mut file = linked_note(4, "theirs");
    file.item.kind = ViewKind::File;

    let there = vec![older(), linked_note(3, "theirs"), file];
    let (wb, cx) = next_app(cx, chat(NodeStatus::Done), all, there);
    let other = other_text_goes_out(Some(2), Some(1));
    assert_eq!(goes_out(&wb, cx), [our_text_goes_out(3), other]);
}

#[gpui::test]
fn a_promise_made_before_the_cards_were_read_is_not_kept_by_an_older_note(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    list_views(&wb, cx, vec![linked_note(3, "")]);
    wb.update(cx, |t, cx| {
        t.note_saves.edit(3, "ours".into(), 0);
        t.flush_note_saves(cx);
    });
    opens(&wb, cx, 2);
    opens_with(&wb, cx, 1, chat(NodeStatus::Done));
    let view = linked_note(3, "theirs");
    let theirs = ServerMsg::event(Event::ViewUpdated { view });
    incoming(&wb, cx, Incoming::msg(theirs));
    let all = left(&wb, cx);

    let there = vec![linked_note(3, "ours"), linked_note(4, "theirs")];
    let (wb, cx) = next_app(cx, chat(NodeStatus::Done), all, there);
    assert_eq!(goes_out(&wb, cx), [other_text_goes_out(Some(2), Some(1))]);
}

#[gpui::test]
fn the_same_words_from_two_notes_get_two_notes(cx: &mut TestAppContext) {
    let (wb, cx) = two_windows_wrote_on(linked_note(3, ""), vec![linked_note(5, "")], cx);
    let of_3 = left(&wb, cx);
    let (wb, cx) = two_windows_wrote_on(linked_note(5, ""), vec![linked_note(3, "")], cx);
    let of_5 = left(&wb, cx);

    let next = |cx: &mut TestAppContext, views| {
        let (wb, cx) = app(cx, chat(NodeStatus::Done));
        opens(&wb, cx, 2);
        finds(&wb, cx, of_3.clone());
        finds(&wb, cx, of_5.clone());
        opens_with(&wb, cx, 1, chat(NodeStatus::Done));
        sent(&wb, cx);
        list_views(&wb, cx, views);
        draw(cx);
        let calls = sent(&wb, cx);
        (calls.into_iter()).partition::<Vec<_>, _>(|c| matches!(c, Call::ViewCreate { .. }))
    };
    let other = || other_text_goes_out(Some(2), Some(1));
    let (notes, ours) = next(cx, vec![linked_note(3, "theirs"), linked_note(5, "theirs")]);
    assert_eq!(notes, [other(), other()]);
    assert_eq!(ours, [our_text_goes_out(3), our_text_goes_out(5)]);

    let one_made = vec![
        linked_note(3, "ours"),
        linked_note(5, "ours"),
        linked_note(6, "theirs"),
    ];
    assert_eq!(next(cx, one_made).0, [other()]);
}

#[gpui::test]
fn a_note_that_was_made_keeps_one_promise_and_not_two(cx: &mut TestAppContext) {
    let (wb, cx) = two_windows_wrote_on(linked_note(3, ""), vec![linked_note(5, "")], cx);
    two_windows_write(&wb, cx, linked_note(5, ""));
    let other = other_text_goes_out(Some(2), Some(1));
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let made = json!(linked_note(6, "theirs"));
            l.model.on_response(&other, Ok(made));
        });
    });
    let all = left(&wb, cx);

    let there = vec![
        linked_note(3, "ours"),
        linked_note(5, "ours"),
        linked_note(6, "theirs"),
    ];
    let (wb, cx) = next_app(cx, chat(NodeStatus::Done), all, there);
    assert_eq!(goes_out(&wb, cx), [other]);
}

#[gpui::test]
fn another_windows_text_goes_to_a_chat_that_is_still_there(cx: &mut TestAppContext) {
    let in_branch = |linked_id| clerse_protocol::View {
        node_id: Some(3),
        linked_id,
        ..linked_note(3, "")
    };
    for linked in [Some(1), None] {
        let (wb, cx) = two_windows_wrote_on(in_branch(linked), vec![], cx);
        let all = left(&wb, cx);

        let mut without_branch = chat(NodeStatus::Done);
        without_branch.pop();
        let ours = clerse_protocol::View {
            item: note_item("ours"),
            ..in_branch(linked)
        };
        let (wb, cx) = next_app(cx, without_branch, all, vec![ours]);
        assert_eq!(goes_out(&wb, cx), [other_text_goes_out(Some(1), linked)]);
    }
}

#[gpui::test]
fn another_windows_text_goes_with_a_chat_that_is_gone(cx: &mut TestAppContext) {
    let (wb, cx) = two_windows_wrote(cx);
    let all = left(&wb, cx);

    let mut another_chat = said(1, None, Role::User, "made after a purge");
    another_chat.created_at = 7;
    let ours = linked_note(3, "ours");
    let (wb, cx) = next_app(cx, vec![another_chat], all, vec![ours]);
    assert_eq!(goes_out(&wb, cx), []);
    assert_eq!(left(&wb, cx), []);
}

#[gpui::test]
fn a_promised_note_keeps_its_chat_when_a_workspace_is_left_before_it_is_read(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = two_windows_wrote(cx);
    let all = left(&wb, cx);
    opens(&wb, cx, 2);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.open_project(1);
            l.model.open_project(2);
        });
    });
    draw(cx);
    assert_eq!(left(&wb, cx), all);
}

pub(super) const NOTE: &str = "win-1152921504606846979";
pub(super) const TURN: &str = "win-edit-frame-1152921504606846979";

pub(super) fn note_with<'a>(
    text: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<Workbench>, &'a mut VisualTestContext) {
    super::zoom_places::with_fonts(cx);
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    view_answer(&wb, cx, a_view(3, note_item(text)));
    let id = crate::viewer::view_win(3);
    assert_eq!(NOTE, format!("win-{id}"));
    super::windows::stand_free(&wb, cx, id, 1100., 124.);
    let r = rect_of(&wb, cx, id);
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera_auto = false;
        t.frozen_ms = Some(1000.);
        t.camera.zoom = 1.;
        t.camera.pan = point(500. - r.x, 300. - r.y);
    });
    cx.update(|w, _| w.activate_window());
    opened(cx);
    sent(&wb, cx);
    (wb, cx)
}

pub(super) struct Letter {
    pub(super) at: Point<Pixels>,
    pub(super) size: f32,
}

pub(super) fn letters(cx: &mut VisualTestContext, letter: char) -> Vec<Letter> {
    letters_in(NOTE, cx, letter)
}

pub(super) fn letters_in(
    card: &'static str,
    cx: &mut VisualTestContext,
    letter: char,
) -> Vec<Letter> {
    use clerse_theme::tokens::{mono_font, ui_font};
    draw(cx);
    let mut body = cx.debug_bounds(card).expect("the card is drawn");
    let head = px(clerse_theme::tokens::VIEW_CARD_TAB_H);
    body.origin.y += head;
    body.size.height -= head;
    let (scale, known) = cx.update(|w, _| {
        let mut known = vec![];
        for family in [ui_font(), mono_font()] {
            for weight in [400., 500., 600.] {
                let run = gpui::TextRun {
                    len: letter.len_utf8(),
                    font: gpui::Font {
                        weight: gpui::FontWeight(weight),
                        ..gpui::font(family.clone())
                    },
                    color: gpui::Hsla::default(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let text = gpui::SharedString::from(letter.to_string());
                let system = w.text_system();
                let shaped = system.shape_text(text, px(14.), &[run], None, None);
                let run = &shaped.unwrap()[0].unwrapped_layout.runs[0];
                known.push((run.font_id, run.glyphs[0].id));
            }
        }
        (w.scale_factor(), known)
    });
    let mut found: Vec<_> = (cx.glyphs().iter())
        .filter(|g| known.contains(&g.glyph))
        .map(|g| Letter {
            at: g.at.map(|v| px(v / scale)),
            size: g.size / scale,
        })
        .filter(|l| body.contains(&l.at))
        .collect();
    found.sort_by_key(|l| (l.at.y, l.at.x));
    found
}

fn shows_marks(cx: &mut VisualTestContext) -> bool {
    !letters(cx, '*').is_empty()
}

fn inside_the_word(cx: &mut VisualTestContext, first_letter: char) -> Point<Pixels> {
    let l = &letters(cx, first_letter)[0];
    l.at + point(px(l.size * 0.75), px(-4.))
}

pub(super) fn double_click_in(cx: &mut VisualTestContext, first_letter: char) {
    let at = inside_the_word(cx, first_letter);
    double_click(cx, at);
}

#[gpui::test]
fn a_note_shows_its_markdown_rendered(cx: &mut TestAppContext) {
    let (_wb, cx) = note_with("a **Quick** word", cx);
    assert_eq!(letters(cx, 'Q').len(), 1);
    assert!(!shows_marks(cx));
}

#[gpui::test]
fn a_rendered_note_has_the_sizes_of_its_design_and_keeps_its_line_breaks(cx: &mut TestAppContext) {
    let (_wb, cx) = note_with("# Heading\n\n## Judge\n\n### Kind\n\nQuiet\nQuiet", cx);
    let sizes = ['H', 'J', 'K', 'Q'].map(|c| letters(cx, c)[0].size.round());
    assert_eq!(sizes, [19., 16., 14., 14.]);
    let quiet = letters(cx, 'Q');
    let line = f32::from(quiet[1].at.y - quiet[0].at.y);
    assert!((line - 22.4).abs() < 0.6, "{line}");
}

#[gpui::test]
fn a_double_click_edits_a_note_at_that_place_and_its_line_stays(cx: &mut TestAppContext) {
    let long = |of: &str| format!("Some {of} words\n\n").repeat(30);
    let table = [
        ("a **Quick** word".to_string(), 0.),
        ("one\n\ntwo\n\nthree\n\na **Quick** word\n\nlast".into(), 0.),
        (
            "- a\n- b\n- c\n- d\n- e\n- f\n- g **Quick** word".into(),
            0.,
        ),
        ("`code` and `more` then **Quick** word".into(), 0.),
        ("one\ntwo\n\n> three\n> **Quick** word".into(), 0.),
        ("| A | B |\n|---|---|\n| x | **Quick** word |".into(), 0.),
        ("| A | B |\n|---|:-:|\n| x | **Quick** word |".into(), 0.),
        (
            "| A | B |\n|---|--:|\n| x | so many words that they need more than one row **Quick** |"
                .into(),
            0.,
        ),
        (
            format!("{}a **Quick** word\n\n{}", long("first"), long("last")),
            -800.,
        ),
    ];
    for (text, wheel) in table {
        let (wb, cx) = note_with(&text, cx);
        let middle = cx.debug_bounds(NOTE).unwrap().center();
        cx.simulate_event(gpui::ScrollEvent {
            position: middle,
            delta: ScrollDelta::Pixels(point(px(0.), px(wheel))),
            ..Default::default()
        });
        assert!(!shows_marks(cx), "{text}: rendered at first");
        let at = inside_the_word(cx, 'Q');
        click(cx, at);
        assert!(!shows_marks(cx), "{text}: one click does not edit");
        let before = letters(cx, 'Q')[0].at.y;
        double_click_in(cx, 'Q');
        assert!(shows_marks(cx), "{text}: edited");
        let moved = f32::from(letters(cx, 'Q')[0].at.y - before);
        assert!(moved.abs() < 1., "{text}: moved by {moved}");

        cx.simulate_input("Z");
        let typed = note_shows(&wb, cx);
        assert_eq!(typed.replace('Z', ""), text);
        assert!(typed.contains("QZuick"), "{typed}");
    }
}

#[gpui::test]
fn escape_and_the_eye_show_a_note_rendered_and_the_pen_edits_it(cx: &mut TestAppContext) {
    let (wb, cx) = note_with("a **Quick** word", cx);
    assert!(!shows_marks(cx));
    double_click_in(cx, 'Q');
    cx.simulate_input("Z");
    cx.simulate_keystrokes("escape");
    assert!(!shows_marks(cx));
    assert_eq!(letters(cx, 'Z').len(), 1, "what was typed is rendered");
    let saved = |cx: &mut VisualTestContext| {
        let mut saved = saved_text(&sent(&wb, cx));
        saved.pop().and_then(|(text, _)| text)
    };
    assert_eq!(saved(cx).as_deref(), Some("a **QZuick** word"));

    click_on(cx, TURN);
    assert!(shows_marks(cx));
    assert!(cx.update(|w, app| wb.read(app).note_focused(w, app)));
    cx.simulate_input("Y");
    click_on(cx, TURN);
    assert!(!shows_marks(cx));
    assert!(!cx.update(|w, app| wb.read(app).note_focused(w, app)));
    let text = saved(cx).expect("saved on leaving");
    assert_eq!(text.replace('Y', ""), "a **QZuick** word");
}

#[gpui::test]
fn a_line_stays_when_a_note_is_shown_rendered_again(cx: &mut TestAppContext) {
    let some = "Some words\n\n".repeat(40);
    let text = format!("**Top**\n\n{some}a **Quick** word\n\n{some}");
    let (_wb, cx) = note_with(&text, cx);
    assert!(!shows_marks(cx));
    let middle = cx.debug_bounds(NOTE).unwrap().center();
    cx.simulate_event(gpui::ScrollEvent {
        position: middle,
        delta: ScrollDelta::Pixels(point(px(0.), px(-1050.))),
        ..Default::default()
    });
    double_click_in(cx, 'Q');
    cx.simulate_keystrokes("right");
    let before = letters(cx, 'Q')[0].at.y;
    cx.simulate_keystrokes("escape");
    assert!(!shows_marks(cx));
    let moved = f32::from(letters(cx, 'Q')[0].at.y - before);
    assert!(moved.abs() < 1., "moved by {moved}");
}

#[gpui::test]
fn a_rendered_note_shows_what_another_window_wrote(cx: &mut TestAppContext) {
    for had in ["a **Quick** word", ""] {
        let (wb, cx) = note_with(had, cx);
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| told(l, "**Zebra**"));
        });
        cx.run_until_parked();
        assert_eq!((letters(cx, 'Q').len(), letters(cx, 'Z').len()), (0, 1));
        assert!(!shows_marks(cx), "{had:?}");
    }
}

#[gpui::test]
fn an_empty_note_that_is_left_still_says_write_a_note(cx: &mut TestAppContext) {
    let (_wb, cx) = note_with("", cx);
    let hint = |cx: &mut VisualTestContext| letters(cx, 'W').len();
    assert_eq!(hint(cx), 1);
    click_on(cx, TURN);
    assert_eq!(hint(cx), 1);
    double_click_in(cx, 'W');
    cx.simulate_input("**Zebra**");
    cx.simulate_keystrokes("escape");
    assert_eq!((hint(cx), letters(cx, 'Z').len()), (0, 1));
    assert!(!shows_marks(cx));
}

#[gpui::test]
fn a_double_click_on_a_link_in_a_note_does_not_edit(cx: &mut TestAppContext) {
    let link = "see [**Quick**](https://a.b) there";
    for text in [link.into(), format!("| A long head |\n|--:|\n| {link} |")] {
        let (wb, cx) = note_with(&text, cx);
        double_click_in(cx, 'Q');
        assert!(!shows_marks(cx), "{text}");
        assert!(!cx.update(|w, app| wb.read(app).note_focused(w, app)));
    }
}

#[gpui::test]
fn escape_shows_a_note_rendered_and_leaves_what_else_is_open(cx: &mut TestAppContext) {
    let side_question = |cx: &mut TestAppContext| {
        let (wb, cx) = note_with("a **Quick** word", cx);
        wb.update_in(cx, |t, w, cx| t.open_btw_on(1, w, cx));
        let open = |t: &Workbench| t.btw.panel.is_some();
        escape_in_the_note(&wb, cx, open);
    };
    let words_for_a_request = |cx: &mut TestAppContext| {
        let (wb, cx) = note_with("a **Quick** word", cx);
        incoming(&wb, cx, request("r1", 1));
        wb.update_in(cx, |t, w, cx| t.start_perm_reply(Some(1), w, cx));
        let open = |t: &Workbench| t.perm_reply.is_some();
        escape_in_the_note(&wb, cx, open);
    };
    side_question(cx);
    words_for_a_request(cx);
}

fn escape_in_the_note(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    open: fn(&Workbench) -> bool,
) {
    cx.run_until_parked();
    double_click_in(cx, 'Q');
    assert!(shows_marks(cx));
    assert!(wb.read_with(cx, |t, _| open(t)), "open beside the note");
    cx.simulate_keystrokes("escape");
    assert!(!shows_marks(cx), "one Esc shows the note rendered");
    assert!(wb.read_with(cx, |t, _| open(t)), "it was not meant");
    cx.simulate_keystrokes("escape");
    assert!(!wb.read_with(cx, |t, _| open(t)), "the next Esc closes it");
}

#[gpui::test]
fn a_note_that_renders_to_nothing_shows_its_text(cx: &mut TestAppContext) {
    let texts = [
        "[Quick]: https://a.b/spec",
        "![](https://a.b/Quick.png)",
        "\n[one]: https://a.b/1\r\n[Quick]: https://a.b/2\n",
    ];
    for text in texts {
        let (wb, cx) = note_with(text, cx);
        let drawn = ['Q', 'W'].map(|c| letters(cx, c).len());
        assert_eq!(drawn, [1, 0], "{text}: its text and not the hint");
        let before = letters(cx, 'Q')[0].at.y;
        double_click_in(cx, 'Q');
        let moved = f32::from(letters(cx, 'Q')[0].at.y - before);
        assert!(moved.abs() < 1., "{text}: moved by {moved}");
        cx.simulate_input("Z");
        assert!(note_shows(&wb, cx).contains("QZuick"), "{text}");
    }
}

pub(super) fn another_window_writes(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    text: &str,
) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let mut view = l.model.views[0].clone();
            view.item = note_item(text);
            l.model.apply(Event::ViewUpdated { view });
        });
    });
    cx.run_until_parked();
}

#[gpui::test]
fn a_note_emptied_by_another_window_is_edited_where_its_link_was(cx: &mut TestAppContext) {
    let (wb, cx) = note_with("[Write a note](https://a.b)", cx);
    another_window_writes(&wb, cx, "");
    double_click_in(cx, 'W');
    assert!(cx.update(|w, app| wb.read(app).note_focused(w, app)));
}

#[gpui::test]
fn the_editor_of_an_emptied_note_begins_where_the_page_does(cx: &mut TestAppContext) {
    let long = "long/".repeat(80);
    let (wb, cx) = note_with(&format!("[a](https://a.b/{long})\n\n**Quick**"), cx);
    click_on(cx, TURN);
    cx.simulate_keystrokes(&["down"; 20].join(" "));
    cx.simulate_keystrokes("escape");
    assert!(!shows_marks(cx));
    another_window_writes(&wb, cx, "");
    let page = letters(cx, 'W')[0].at.y;
    click_on(cx, TURN);
    assert!(cx.update(|w, app| wb.read(app).note_focused(w, app)));
    let moved = f32::from(letters(cx, 'W')[0].at.y - page);
    assert!(moved.abs() < 1., "blank room of {moved} is left above");
}

pub(super) fn checkbox_beside(l: &Letter) -> Point<Pixels> {
    let scale = l.size / clerse_theme::tokens::TYPE_BODY;
    l.at + point(px(-15. * scale), px(-5. * scale))
}

fn pressable_at(cx: &mut VisualTestContext, at: Point<Pixels>) -> Option<gpui::Size<Pixels>> {
    let found = cx.pressables();
    let mut sizes = (found.iter()).filter(|(_, b)| b.contains(&at));
    sizes.next().map(|(_, b)| b.size)
}

fn saved_after_a_quiet_moment(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
) -> Vec<Option<String>> {
    assert_eq!(saved_text(&sent(wb, cx)), vec![], "nothing at once");
    wb.update(cx, |t, _| t.frozen_ms = t.frozen_ms.map(|ms| ms + 600.));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    cx.run_until_parked();
    let saved = saved_text(&sent(wb, cx));
    saved.into_iter().map(|(text, _)| text).collect()
}

#[gpui::test]
fn a_click_on_a_checkbox_in_a_note_changes_its_one_character_and_a_second_changes_it_back(
    cx: &mut TestAppContext,
) {
    let table = [
        (
            "- [ ] Qa\n- [ ] Qb\n- [ ] Qc",
            "- [ ] Qa\n- [x] Qb\n- [ ] Qc",
        ),
        (
            "- [x] Qa\n- [x] Qb\n- [x] Qc",
            "- [x] Qa\n- [ ] Qb\n- [x] Qc",
        ),
        (
            "- [ ] Qa\n  - [ ] Qb\n    - [ ] Qc",
            "- [ ] Qa\n  - [x] Qb\n    - [ ] Qc",
        ),
        (
            "ü [ ]\n\n1. [ ] Qa\n\n> - no\n>   1. [x] Qb [x]\n\n* [ ] Qc",
            "ü [ ]\n\n1. [ ] Qa\n\n> - no\n>   1. [ ] Qb [x]\n\n* [ ] Qc",
        ),
    ];
    for (text, ticked) in table {
        let (wb, cx) = note_with(text, cx);
        let second = checkbox_beside(&letters(cx, 'Q')[1]);
        click(cx, second);
        assert_eq!(note_shows(&wb, cx), ticked);
        let saved = saved_after_a_quiet_moment(&wb, cx);
        assert_eq!(saved, [Some(ticked.to_string())]);

        click(cx, second);
        let saved = saved_after_a_quiet_moment(&wb, cx);
        assert_eq!(saved, [Some(text.to_string())]);
        assert_eq!(letters(cx, 'Q').len(), 3, "{text}: still rendered");
        assert_eq!(letters(cx, '[').len(), text.matches(" [").count() - 3);
    }
}

#[gpui::test]
fn a_checkbox_in_a_note_takes_clicks_on_16_pixels(cx: &mut TestAppContext) {
    let (_wb, cx) = note_with("- [ ] Quick", cx);
    let at = checkbox_beside(&letters(cx, 'Q')[0]);
    let size = pressable_at(cx, at).expect("the checkbox shows a hand");
    assert!(size.width >= px(16.) && size.height >= px(16.), "{size:?}");
}

#[gpui::test]
fn a_double_click_on_a_checkbox_in_a_note_does_not_edit_it(cx: &mut TestAppContext) {
    let text = "- [ ] Quick\n- [ ] more";
    let (wb, cx) = note_with(text, cx);
    let at = checkbox_beside(&letters(cx, 'Q')[0]);
    double_click(cx, at);
    assert_eq!(letters(cx, '[').len(), 0, "still rendered");
    assert!(!cx.update(|w, app| wb.read(app).note_focused(w, app)));
    assert_eq!(note_shows(&wb, cx), text, "ticked and unticked");
}

#[gpui::test]
fn clicks_on_a_checkbox_that_come_before_the_next_frame_all_count(cx: &mut TestAppContext) {
    let text = "- [ ] Quick\n- [ ] more";
    let (wb, cx) = note_with(text, cx);
    let note = wb.read_with(cx, |t, _| t.windows[&crate::viewer::view_win(3)].clone());
    for (clicks, shown) in [(2, text), (3, "- [x] Quick\n- [ ] more")] {
        note.update(cx, |note, cx| {
            for _ in 0..clicks {
                note.tick_note(0, cx);
            }
        });
        draw(cx);
        assert_eq!(note_shows(&wb, cx), shown, "{clicks} clicks");
    }
}

#[gpui::test]
fn a_click_does_not_tick_what_another_window_moved_before_the_next_frame(cx: &mut TestAppContext) {
    for new in ["new and long", "Quack"] {
        let (wb, cx) = note_with("- [ ] Quick\n- [ ] more", cx);
        let note = wb.read_with(cx, |t, _| t.windows[&crate::viewer::view_win(3)].clone());
        let theirs = format!("- [ ] {new}\n- [ ] Quick\n- [ ] more");
        note.update(cx, |note, cx| {
            note.follow_note(&theirs, cx);
            note.tick_note(1, cx);
        });
        draw(cx);
        assert_eq!(note_shows(&wb, cx), theirs);
    }
}

#[gpui::test]
fn two_clicks_give_a_checkbox_back_as_it_was_written(cx: &mut TestAppContext) {
    let text = "- [X] Qa\n- [\t] Qb";
    let (wb, cx) = note_with(text, cx);
    let boxes: Vec<_> = letters(cx, 'Q').iter().map(checkbox_beside).collect();
    for at in &boxes {
        click(cx, *at);
    }
    assert_eq!(note_shows(&wb, cx), "- [ ] Qa\n- [x] Qb");
    for at in &boxes {
        click(cx, *at);
    }
    assert_eq!(note_shows(&wb, cx), text);
}

#[gpui::test]
fn a_mark_comes_back_after_the_editor_was_opened_and_left(cx: &mut TestAppContext) {
    let (wb, cx) = note_with("- [X] Quick", cx);
    let at = checkbox_beside(&letters(cx, 'Q')[0]);
    click(cx, at);
    assert_eq!(note_shows(&wb, cx), "- [ ] Quick");
    click_on(cx, TURN);
    assert_eq!(letters(cx, '[').len(), 1, "the editor is open");
    click_on(cx, TURN);
    click(cx, at);
    assert_eq!(note_shows(&wb, cx), "- [X] Quick");
}

#[gpui::test]
fn a_press_does_not_tick_what_another_window_puts_under_it(cx: &mut TestAppContext) {
    let (wb, cx) = note_with("- [ ] Quick\n- [ ] Quiet", cx);
    let second = checkbox_beside(&letters(cx, 'Q')[1]);
    let none = Modifiers::default();
    cx.simulate_mouse_move(second, None, none);
    cx.simulate_mouse_down(second, MouseButton::Left, none);
    let theirs = "- [ ] new\n- [ ] Quick\n- [ ] Quiet";
    another_window_writes(&wb, cx, theirs);
    draw(cx);
    cx.simulate_mouse_up(second, MouseButton::Left, none);
    cx.run_until_parked();
    assert_eq!(note_shows(&wb, cx), theirs);
}

fn zoomed(wb: &Entity<Workbench>, cx: &mut VisualTestContext, zoom: f32) {
    wb.update(cx, |t, cx| t.set_zoom(zoom, point(500., 300.), cx));
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    cx.run_until_parked();
}

#[gpui::test]
fn a_checkbox_in_a_note_that_is_zoomed_out_takes_clicks_on_16_pixels(cx: &mut TestAppContext) {
    let (wb, cx) = note_with("- [ ] Quick\n- [ ] more", cx);
    for zoom in [0.8, 0.61] {
        zoomed(&wb, cx, zoom);
        let at = checkbox_beside(&letters(cx, 'Q')[0]);
        let size = pressable_at(cx, at).expect("the checkbox shows a hand");
        assert!(
            size.width >= px(16.) && size.height >= px(16.),
            "{size:?} at {zoom}"
        );
    }
}

#[gpui::test]
fn checkboxes_in_a_note_far_away_each_take_their_own_clicks(cx: &mut TestAppContext) {
    let above = "above\n\n".repeat(9);
    let (wb, cx) = note_with(&format!("{above}- [ ] Qa\n- [ ] Qb\n  - [ ] Qc"), cx);
    zoomed(&wb, cx, 0.2);
    let boxes: Vec<_> = letters(cx, 'Q').iter().map(checkbox_beside).collect();
    click(cx, boxes[0]);
    let shown = note_shows(&wb, cx);
    assert_eq!(shown[above.len()..], *"- [x] Qa\n- [ ] Qb\n  - [ ] Qc");
    click(cx, boxes[1]);
    let shown = note_shows(&wb, cx);
    assert_eq!(shown[above.len()..], *"- [x] Qa\n- [x] Qb\n  - [ ] Qc");
    double_click(cx, boxes[0]);
    assert_eq!(note_shows(&wb, cx), shown, "ticked and unticked");
    assert!(!cx.update(|w, app| wb.read(app).note_focused(w, app)));
}

#[gpui::test]
fn a_press_far_away_does_not_tick_what_scrolls_under_it(cx: &mut TestAppContext) {
    let text = "above\n\n".repeat(9) + &"- [ ] Quick\n".repeat(40);
    let (wb, cx) = note_with(&text, cx);
    zoomed(&wb, cx, 0.2);
    let boxes: Vec<_> = letters(cx, 'Q').iter().map(checkbox_beside).collect();
    let (second, none) = (boxes[1], Modifiers::default());
    cx.simulate_mouse_move(second, None, none);
    cx.simulate_mouse_down(second, MouseButton::Left, none);
    cx.simulate_event(gpui::ScrollEvent {
        position: second,
        delta: ScrollDelta::Pixels(point(px(0.), second.y - boxes[2].y)),
        ..Default::default()
    });
    let third = checkbox_beside(&letters(cx, 'Q')[2]);
    let off = (third.y - second.y).abs();
    assert!(off <= px(1.), "the third is under the pointer: {off:?}");
    cx.simulate_mouse_up(second, MouseButton::Left, none);
    cx.run_until_parked();
    assert_eq!(note_shows(&wb, cx), text);
}

#[gpui::test]
fn a_click_beside_a_checkbox_far_away_does_not_tick_it(cx: &mut TestAppContext) {
    let text = "above\n\n".repeat(9) + "- [ ] Quick\n- [ ] Quiet";
    let (wb, cx) = note_with(&text, cx);
    zoomed(&wb, cx, 0.2);
    let second = checkbox_beside(&letters(cx, 'Q')[1]);
    click(cx, second + point(px(8.), px(0.)));
    assert_eq!(note_shows(&wb, cx), text);
}

#[gpui::test]
fn a_click_where_two_checkboxes_meet_ticks_one(cx: &mut TestAppContext) {
    let (wb, cx) = note_with("- [ ]\n  - [ ] Quick", cx);
    zoomed(&wb, cx, 0.61);
    draw(cx);
    let card = cx.debug_bounds(NOTE).expect("the card is drawn");
    let mut body = card;
    body.origin.y += px(clerse_theme::tokens::VIEW_CARD_TAB_H * 0.61);
    let targets = cx.pressables();
    let boxes: Vec<_> = (targets.iter().map(|(_, b)| *b))
        .filter(|b| b.size.width <= px(17.) && body.contains(&b.center()))
        .collect();
    let [outer, inner] = boxes[..] else {
        panic!("two checkboxes: {boxes:?}");
    };
    let between = (outer.center() + inner.center()) / 2.;
    assert!(
        outer.contains(&between) && inner.contains(&between),
        "{between:?} is in both: {boxes:?}"
    );
    click(cx, between);
    let shown = note_shows(&wb, cx);
    let one_ticked = ["- [x]\n  - [ ] Quick", "- [ ]\n  - [x] Quick"];
    assert!(one_ticked.contains(&shown.as_str()), "{shown:?}");
}

#[gpui::test]
fn a_double_click_on_the_first_letter_beside_a_checkbox_edits_the_note(cx: &mut TestAppContext) {
    let (wb, cx) = note_with("- [ ] Quick", cx);
    zoomed(&wb, cx, 0.61);
    let left_edge = letters(cx, 'Q')[0].at - point(px(0.), px(3.));
    double_click(cx, left_edge);
    assert_eq!(note_shows(&wb, cx), "- [ ] Quick");
    assert!(cx.update(|w, app| wb.read(app).note_focused(w, app)));
}

#[gpui::test]
fn a_checkbox_in_a_chat_message_stays_a_picture(cx: &mut TestAppContext) {
    super::zoom_places::with_fonts(cx);
    let (wb, cx) = open_live(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.nodes[1].content.text = "- [ ] Quick\n- [x] more".into();
        l.dirty = true;
    });
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    advance_chats(cx, 1.);
    let chat = wb.read_with(cx, |t, _| t.scene.windows[0].id);
    let quick = letters_in(sel(format!("win-{chat}")), cx, 'Q');
    let at = checkbox_beside(&quick[0]);
    assert_eq!(pressable_at(cx, at), None);
    click(cx, at);
    draw(cx);
    sent(&wb, cx);
    let before = cx.scene();
    click(cx, at);
    draw(cx);
    assert_eq!(sent(&wb, cx), vec![]);
    assert_eq!(cx.scene(), before);
}

#[gpui::test]
fn ctrl_home_and_ctrl_end_go_to_the_ends_of_a_note(cx: &mut TestAppContext) {
    let (wb, cx) = focused_note(cx);
    to_the_ends_of_the_text(cx, |cx| note_shows(&wb, cx));
}
