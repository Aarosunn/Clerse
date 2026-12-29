use super::text::selection_rows;
use super::*;
use gpui::TestAppContext;

fn drawn<'a>(
    text: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<NoteEditor>, &'a mut gpui::VisualTestContext) {
    let (e, cx) = cx.add_window_view(|w, cx| NoteEditor::new(text, None, w, cx));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    (e, cx)
}

#[gpui::test]
fn up_and_down_move_by_row_and_keep_the_column(cx: &mut TestAppContext) {
    let (e, cx) = drawn("abcd\nx\nefgh", cx);
    e.update_in(cx, |e, w, cx| {
        e.buf.move_to(3, false);
        e.down(&Down, w, cx);
        assert_eq!(e.buf.cursor(), 6, "the short line's end");
        e.down(&Down, w, cx);
        assert_eq!(e.buf.cursor(), 10, "the column comes back");
        e.down(&Down, w, cx);
        assert_eq!(e.buf.cursor(), 11, "past the last row: the end");
        e.up(&Up, w, cx);
        e.up(&Up, w, cx);
        assert_eq!(e.buf.cursor(), 3);
        e.up(&Up, w, cx);
        assert_eq!(e.buf.cursor(), 0, "past the first row: the start");
    });
}

#[gpui::test]
fn each_history_recall_replays_the_rise(cx: &mut TestAppContext) {
    let (e, cx) = drawn("", cx);
    e.update(cx, |e, _| {
        e.recall("one".into());
        e.recall("two".into());
        assert_eq!((e.text(), e.recalls), ("two", 2));
    });
}

#[gpui::test]
fn a_click_puts_the_caret_under_the_pointer(cx: &mut TestAppContext) {
    let (e, cx) = drawn("ab\ncd", cx);
    let b = cx.debug_bounds("note-editor").expect("drawn");
    let (text, lh) = e.read_with(cx, |e, _| {
        let l = e.layout.as_ref().unwrap();
        (l.origin, l.line_height)
    });
    cx.simulate_click(
        point(b.right() - px(2.), text.y + lh * 1.5),
        Default::default(),
    );
    assert_eq!(e.read_with(cx, |e, _| e.buf.cursor()), 5);
    for at in [
        text + point(px(1.), lh * 0.5),
        b.origin + point(px(1.), px(1.)),
    ] {
        cx.simulate_click(
            point(b.right() - px(2.), text.y + lh * 1.5),
            Default::default(),
        );
        cx.simulate_click(at, Default::default());
        assert_eq!(e.read_with(cx, |e, _| e.buf.cursor()), 0);
    }
}

#[gpui::test]
fn a_click_on_an_emoji_goes_to_its_nearer_side(cx: &mut TestAppContext) {
    let (e, cx) = drawn("a👍🏽b", cx);
    let (at, char_w) = e.read_with(cx, |e, _| {
        let l = e.layout.as_ref().unwrap();
        let start = l.origin + point(px(0.), l.line_height * 0.5);
        (start, l.lines[0].1.unwrapped_layout.x_for_index(1))
    });
    for (x, caret) in [
        (0.8, 1),
        (1.2, 1),
        (2.8, 1),
        (3.2, 9),
        (4.8, 9),
        (5.2, 9),
        (5.8, 10),
    ] {
        cx.simulate_click(at + point(char_w * x, px(0.)), Default::default());
        assert_eq!(e.read_with(cx, |e, _| e.buf.cursor()), caret, "at {x}");
    }
}

#[test]
fn selection_rows_handles_float_drift_and_empty_layout_does_not_panic() {
    let lh = px(22.4);
    let a = point(px(10.), px(237.5));
    let b = point(px(40.), px(304.7));
    assert_eq!(selection_rows(a, b, lh), 4);
    assert_eq!(selection_rows(a, a, lh), 1);

    let empty = Layout {
        origin: point(px(5.), px(7.)),
        line_height: lh,
        lines: Vec::new(),
        placeholder: false,
    };
    assert_eq!(empty.point_of(0), point(px(5.), px(7.)));
    assert_eq!(empty.index_at(point(px(20.), px(20.))), 0);
}

#[gpui::test]
fn ime_preedit_does_not_emit_edited_and_move_clears_marked(cx: &mut TestAppContext) {
    let (e, cx) = drawn("hi", cx);
    let edited = std::rc::Rc::new(std::cell::Cell::new(0usize));
    let edited_c = edited.clone();
    let _sub = cx.update(|_, app| {
        app.subscribe(&e, move |_, ev, _| {
            if matches!(ev, NoteEvent::Edited) {
                edited_c.set(edited_c.get() + 1);
            }
        })
    });
    e.update_in(cx, |e, w, cx| {
        e.replace_and_mark_text_in_range(None, "ka", Some(0..2), w, cx);
        assert_eq!(e.text(), "hika");
        assert_eq!(e.buf.marked(), Some(2..4));
    });
    assert_eq!(edited.get(), 0, "preedit must not emit NoteEvent::Edited");
    e.update_in(cx, |e, w, cx| {
        assert!(!e.buf.undo(), "preedit must not push an undo snapshot");
        e.left(&Left, w, cx);
        assert_eq!(
            e.buf.marked(),
            None,
            "moving the caret must clear stale marked"
        );
    });
}

fn count_edits(
    e: &Entity<NoteEditor>,
    cx: &mut gpui::VisualTestContext,
) -> (std::rc::Rc<std::cell::Cell<usize>>, Subscription) {
    let n = std::rc::Rc::new(std::cell::Cell::new(0usize));
    let n2 = n.clone();
    let sub = cx.update(|_, app| {
        app.subscribe(e, move |_, ev, _| {
            if matches!(ev, NoteEvent::Edited) {
                n2.set(n2.get() + 1);
            }
        })
    });
    (n, sub)
}

#[gpui::test]
fn undo_after_an_ime_commit_gives_back_the_text_before_the_composition(cx: &mut TestAppContext) {
    let (e, cx) = drawn("hi", cx);
    let (edited, _sub) = count_edits(&e, cx);
    e.update_in(cx, |e, w, cx| {
        e.replace_and_mark_text_in_range(None, "k", None, w, cx);
        e.replace_and_mark_text_in_range(None, "ka", None, w, cx);
        e.replace_text_in_range(None, "か", w, cx);
        assert_eq!(e.text(), "hiか");
    });
    assert_eq!(edited.get(), 1);
    e.update_in(cx, |e, w, cx| {
        e.undo(&Undo, w, cx);
        assert_eq!(e.text(), "hi", "back to before the composition");
        e.redo(&Redo, w, cx);
        assert_eq!(e.text(), "hiか");
    });
}

#[gpui::test]
fn a_caret_move_mid_composition_commits_the_preedit(cx: &mut TestAppContext) {
    let (e, cx) = drawn("hi", cx);
    let (edited, _sub) = count_edits(&e, cx);
    e.update_in(cx, |e, w, cx| {
        e.replace_and_mark_text_in_range(None, "ka", None, w, cx);
        e.left(&Left, w, cx);
        assert_eq!(e.text(), "hika");
        assert_eq!(e.marked_text_range(w, cx), None);
    });
    assert_eq!(edited.get(), 1, "the kept preedit is saved");
    e.update_in(cx, |e, w, cx| {
        e.undo(&Undo, w, cx);
        assert_eq!(e.text(), "hi");
    });
}

#[gpui::test]
fn a_blur_mid_composition_keeps_and_saves_the_preedit(cx: &mut TestAppContext) {
    let (e, cx) = drawn("hi", cx);
    cx.update(|w, _| w.activate_window());
    e.update_in(cx, |e, w, cx| e.focus.focus(w, cx));
    cx.run_until_parked();
    let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = events.clone();
    let _sub = cx.update(|_, app| {
        app.subscribe(&e, move |_, ev, _| {
            seen.borrow_mut().push(match ev {
                NoteEvent::Edited => "edited",
                NoteEvent::Blurred => "blurred",
                NoteEvent::Submitted => "submitted",
                NoteEvent::Cancelled => "cancelled",
            });
        })
    });
    e.update_in(cx, |e, w, cx| {
        e.replace_and_mark_text_in_range(None, "ka", None, w, cx);
    });
    cx.update(gpui::Window::blur);
    cx.run_until_parked();
    assert_eq!(*events.borrow(), ["edited", "blurred"]);
    e.read_with(cx, |e, _| {
        assert_eq!((e.text(), e.buf.marked()), ("hika", None));
    });
}

fn composer_drawn<'a>(
    text: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<NoteEditor>, &'a mut gpui::VisualTestContext) {
    let (e, cx) = cx.add_window_view(|w, cx| NoteEditor::composer("Ask", chat_box(), w, cx));
    e.update(cx, |e, _| e.fill(text.into()));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    (e, cx)
}

fn heard(
    e: &Entity<NoteEditor>,
    cx: &mut gpui::VisualTestContext,
    f: impl FnOnce(&mut NoteEditor, &mut Window, &mut Context<NoteEditor>),
) -> Vec<String> {
    let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let (a, b, c) = (log.clone(), log.clone(), log.clone());
    let _subs = cx.update(|_, app| {
        (
            app.subscribe(e, move |_, ev: &Submitted, _| {
                a.borrow_mut().push(format!("sent {:?}", ev.0));
            }),
            app.subscribe(e, move |_, ev: &HistoryStep, _| {
                b.borrow_mut().push(format!("history {}", ev.0));
            }),
            app.subscribe(e, move |_, _: &PasteFiles, _| {
                c.borrow_mut().push("files".into());
            }),
        )
    });
    e.update_in(cx, f);
    log.take()
}

#[gpui::test]
fn enter_sends_the_text_and_empties_the_box(cx: &mut TestAppContext) {
    let (e, cx) = composer_drawn("one\ntwo", cx);
    let said = heard(&e, cx, |e, w, cx| e.enter(&Submit, w, cx));
    assert_eq!(said, ["sent \"one\\ntwo\""]);
    e.read_with(cx, |e, _| assert_eq!((e.text(), e.caret()), ("", 0)));
}

#[gpui::test]
fn shift_enter_inserts_a_newline_and_sends_nothing(cx: &mut TestAppContext) {
    let (e, cx) = composer_drawn("ab", cx);
    let said = heard(&e, cx, |e, w, cx| {
        e.buf.move_to(1, false);
        e.newline(&NewLine, w, cx);
    });
    assert!(said.is_empty());
    e.read_with(cx, |e, _| assert_eq!((e.text(), e.caret()), ("a\nb", 2)));
}

#[gpui::test]
fn the_box_is_21_px_for_one_row_63_for_three_and_stops_at_110(cx: &mut TestAppContext) {
    struct Holder(Entity<NoteEditor>);
    impl Render for Holder {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            gpui::div().child(self.0.clone())
        }
    }
    let (holder, cx) = cx.add_window_view(|w, cx| {
        Holder(cx.new(|cx| NoteEditor::composer("Ask", chat_box(), w, cx)))
    });
    let e = holder.read_with(cx, |holder, _| holder.0.clone());
    for (rows, want) in [(1, 21.), (3, 63.), (10, 110.)] {
        let text = vec!["x"; rows].join("\n");
        e.update(cx, |e, _| e.fill(text));
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        let h = f32::from(cx.debug_bounds("note-field").expect("drawn").size.height);
        assert!((h - want).abs() < 0.5, "{rows} rows are {h} px, not {want}");
    }
}

#[gpui::test]
fn up_and_down_ask_for_history_only_on_the_first_and_last_row(cx: &mut TestAppContext) {
    let (e, cx) = composer_drawn("ab\ncd\nef", cx);
    let said = heard(&e, cx, |e, w, cx| {
        e.up(&Up, w, cx);
        assert_eq!(e.caret(), 5, "row 3 to row 2, same column");
        e.up(&Up, w, cx);
        assert_eq!(e.caret(), 2, "row 2 to row 1");
    });
    assert!(said.is_empty(), "no history from inside the text: {said:?}");
    let said = heard(&e, cx, |e, w, cx| e.up(&Up, w, cx));
    assert_eq!(said, ["history -1"]);
    let said = heard(&e, cx, |e, w, cx| {
        e.down(&Down, w, cx);
        e.down(&Down, w, cx);
        assert_eq!(e.caret(), 8);
    });
    assert!(said.is_empty());
    let said = heard(&e, cx, |e, w, cx| e.down(&Down, w, cx));
    assert_eq!(said, ["history 1"]);
    let said = heard(&e, cx, |e, w, cx| e.select_up(&SelectUp, w, cx));
    assert!(said.is_empty());
}

#[gpui::test]
fn a_paste_keeps_newlines_and_without_text_asks_for_an_image(cx: &mut TestAppContext) {
    let (e, cx) = composer_drawn("", cx);
    cx.write_to_clipboard(ClipboardItem::new_string("a\r\nb\nc".into()));
    let said = heard(&e, cx, |e, w, cx| e.paste(&Paste, w, cx));
    assert!(said.is_empty());
    e.read_with(cx, |e, _| assert_eq!(e.text(), "a\nb\nc"));
    cx.write_to_clipboard(ClipboardItem::new_image(&gpui::Image::empty()));
    let said = heard(&e, cx, |e, w, cx| e.paste(&Paste, w, cx));
    assert_eq!(said, ["files"]);

    let name = ClipboardItem::new_string("file:///w/a.txt".into());
    let mut entries = vec![gpui::ClipboardEntry::ExternalPaths(gpui::ExternalPaths(
        vec!["/w/a.txt".into()].into(),
    ))];
    entries.extend(name.clone().into_entries());
    cx.write_to_clipboard(ClipboardItem { entries });
    let said = heard(&e, cx, |e, w, cx| e.paste(&Paste, w, cx));
    assert_eq!(said, ["files"]);
    e.read_with(cx, |e, _| assert_eq!(e.text(), "a\nb\nc"));
    cx.write_to_clipboard(name);
    let said = heard(&e, cx, |e, w, cx| e.paste(&Paste, w, cx));
    assert!(said.is_empty());
    e.read_with(cx, |e, _| assert_eq!(e.text(), "a\nb\ncfile:///w/a.txt"));
}

struct Page {
    scroll: gpui::ScrollHandle,
    editor: Entity<NoteEditor>,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        gpui::div()
            .id("page")
            .w(px(300.))
            .h(px(60.))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(self.editor.clone())
    }
}

fn long_text_in_a_page(cx: &mut TestAppContext) -> (Entity<Page>, &mut gpui::VisualTestContext) {
    cx.update(crate::app::bind_keys);
    let scroll = gpui::ScrollHandle::new();
    let handle = scroll.clone();
    let (page, cx) = cx.add_window_view(|w, cx| Page {
        editor: cx.new(|cx| NoteEditor::new("", Some(handle), w, cx)),
        scroll,
    });
    cx.update(|w, _| w.activate_window());
    let e = page.read_with(cx, |p, _| p.editor.clone());
    e.update_in(cx, |e, w, cx| e.focus.focus(w, cx));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    e.update_in(cx, |e, w, cx| {
        e.replace_text_in_range(None, &"line\n".repeat(12), w, cx);
    });
    cx.run_until_parked();
    (page, cx)
}

fn assert_caret_in_sight(page: &Entity<Page>, cx: &mut gpui::VisualTestContext, at: usize) {
    let (caret, lh, cursor, view) = page.read_with(cx, |p, cx| {
        let e = p.editor.read(cx);
        let l = e.layout.as_ref().unwrap();
        let cursor = e.buf.cursor();
        (l.point_of(cursor), l.line_height, cursor, p.scroll.bounds())
    });
    assert_eq!(cursor, at);
    assert!(
        caret.y >= view.top() && caret.y + lh <= view.bottom(),
        "caret at {:?} is outside the box {view:?}",
        caret.y
    );
}

#[gpui::test]
fn typing_past_the_bottom_scrolls_the_caret_into_view(cx: &mut TestAppContext) {
    let (page, cx) = long_text_in_a_page(cx);
    assert_caret_in_sight(&page, cx, 60);
}

#[gpui::test]
fn the_ends_of_a_long_text_scroll_into_view(cx: &mut TestAppContext) {
    let (page, cx) = long_text_in_a_page(cx);
    for (keys, at, selected) in [
        ("ctrl-home", 0, 0..0),
        ("ctrl-end", 60, 60..60),
        ("ctrl-shift-home", 0, 0..60),
        ("ctrl-shift-end", 60, 60..60),
        ("ctrl-home ctrl-shift-end", 60, 0..60),
    ] {
        cx.simulate_keystrokes(keys);
        assert_caret_in_sight(&page, cx, at);
        let sel = page.read_with(cx, |p, cx| p.editor.read(cx).buf.selection());
        assert_eq!(sel, selected, "{keys}");
    }
}
