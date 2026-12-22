//! A chat's description row: click it, write, and what reaches the daemon. The row shows only once
//! the chat has a description (the page draws no "Add a description" line, owner 2026-12-20).

use super::*;
use clerse_protocol::{Author, ChatDescribed, ErrorCode, RpcError};

fn update(description: &str) -> Call {
    Call::ChatUpdate {
        node_id: 1,
        title: None,
        tab_named: None,
        description: Some(description.into()),
        by: Author::Owner,
        collection: None,
        state: None,
    }
}

/// The chat's root node as the daemon stores it after a write.
fn described(text: &str, by: Author) -> Event {
    let mut n = node(1, None, Role::User);
    n.content.description = Some(text.into());
    n.content.described_by = Some(by);
    Event::NodeUpdated { node: n }
}

/// The chat's description is now `text`, the owner's: the row shows it.
fn describe(wb: &Entity<Workbench>, cx: &mut VisualTestContext, text: &str) {
    turn_ends(wb, cx, described(text, Author::Owner));
    sent(wb, cx);
}

/// A live canvas in an active window (the field's blur only runs in one).
fn open_about(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.update(|w, _| w.activate_window());
    (wb, cx)
}

fn editing(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> bool {
    wb.read_with(cx, |t, _| t.about_edit.is_some())
}

/// The shown row's text (None: no row).
fn row(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    wb.read_with(cx, |t, _| {
        let a = t.scene.windows[0]
            .about
            .clone()
            .expect("a chat with messages has a description");
        a.shown().map(str::to_owned)
    })
}

fn answered(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    r: Result<serde_json::Value, RpcError>,
) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_response(&Call::ChatDescribe { node_id: 1 }, r);
            l.dirty = true;
        })
    });
    cx.run_until_parked();
}

#[gpui::test]
fn the_row_opens_a_field_that_enter_saves_and_esc_cancels(cx: &mut TestAppContext) {
    let (wb, cx) = open_about(cx);
    sent(&wb, cx);
    assert_eq!(row(&wb, cx), None, "no description: no row");
    assert!(cx.debug_bounds("about-text").is_none());
    describe(&wb, cx, "Daemon");
    assert_eq!(row(&wb, cx), Some("Daemon".into()));
    click_on(cx, "about-text");
    assert!(editing(&wb, cx), "a click opens the field");
    assert!(cx.debug_bounds("about-form").is_some());
    // Esc cancels; what was typed is dropped.
    // Letters the canvas binds (i, e) are text here.
    cx.simulate_input(" not this");
    cx.simulate_keystrokes("escape");
    assert!(!editing(&wb, cx));
    assert!(sent(&wb, cx).is_empty());
    // Enter saves the owner's text, trimmed.
    click_on(cx, "about-text");
    cx.simulate_input(" notes ");
    cx.simulate_keystrokes("enter");
    assert!(!editing(&wb, cx));
    assert_eq!(sent(&wb, cx), vec![update("Daemon notes")]);
}

#[gpui::test]
fn shift_enter_is_a_newline_and_leaving_the_field_saves(cx: &mut TestAppContext) {
    let (wb, cx) = open_about(cx);
    describe(&wb, cx, "one");
    click_on(cx, "about-text");
    cx.simulate_keystrokes("shift-enter");
    cx.simulate_input("two");
    assert!(editing(&wb, cx), "Shift+Enter does not save");
    // A click away (on the empty canvas) saves.
    click(cx, point(px(5.), px(700.)));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert!(!editing(&wb, cx));
    assert_eq!(sent(&wb, cx), vec![update("one\ntwo")]);
}

#[gpui::test]
fn the_field_holds_200_characters_and_unchanged_text_sends_nothing(cx: &mut TestAppContext) {
    let (wb, cx) = open_about(cx);
    describe(&wb, cx, "a");
    click_on(cx, "about-text");
    paste(cx, &"a".repeat(195));
    cx.simulate_input(&"a".repeat(10));
    cx.simulate_keystrokes("enter");
    assert_eq!(sent(&wb, cx), vec![update(&"a".repeat(200))]);
    turn_ends(&wb, cx, described(&"a".repeat(200), Author::Owner));
    // Open it and leave it as it is.
    click_on(cx, "about-text");
    cx.simulate_keystrokes("enter");
    assert!(sent(&wb, cx).is_empty(), "the same text is not sent again");
}

#[gpui::test]
fn enter_on_the_focused_row_opens_the_field(cx: &mut TestAppContext) {
    let (wb, cx) = open_about(cx);
    describe(&wb, cx, "Daemon notes");
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let focus = wb.read_with(cx, |t, cx| {
        t.windows[&1].read(cx).about_focus().expect("a row")
    });
    cx.update(|w, _| w.focus(&focus));
    cx.simulate_keystrokes("enter");
    assert!(editing(&wb, cx));
}

#[gpui::test]
fn let_claude_write_it_asks_and_waits_for_the_answer(cx: &mut TestAppContext) {
    let (wb, cx) = open_about(cx);
    describe(&wb, cx, "Old");
    click_on(cx, "about-text");
    cx.simulate_input(", typed, then handed over");
    click_on(cx, "about-hand");
    assert!(!editing(&wb, cx));
    assert_eq!(
        sent(&wb, cx),
        vec![Call::ChatDescribe { node_id: 1 }],
        "the typed text is not saved: Claude is asked"
    );
    // The old text stays while Claude writes, with no note (the page shows none).
    assert_eq!(row(&wb, cx), Some("Old".into()));
    // Nothing is optimistic: the answer ends the wait, the node event brings the text.
    turn_ends(
        &wb,
        cx,
        described("Why the replay drops lines", Author::Agent),
    );
    answered(
        &wb,
        cx,
        Ok(json!(ChatDescribed {
            description: "Why the replay drops lines".into()
        })),
    );
    assert_eq!(row(&wb, cx), Some("Why the replay drops lines".into()));
}

#[gpui::test]
fn a_busy_answer_keeps_the_owners_text(cx: &mut TestAppContext) {
    let (wb, cx) = open_about(cx);
    turn_ends(&wb, cx, described("mine", Author::Owner));
    click_on(cx, "about-text");
    click_on(cx, "about-hand");
    sent(&wb, cx);
    answered(
        &wb,
        cx,
        Err(RpcError::new(ErrorCode::Busy, "edited meanwhile")),
    );
    assert_eq!(row(&wb, cx), Some("mine".into()));
    let status = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
    assert!(status.contains("kept"), "{status}");
}

#[gpui::test]
fn a_daemon_event_in_insert_mode_leaves_the_field_open_and_focused(cx: &mut TestAppContext) {
    let (wb, cx) = open_about(cx);
    describe(&wb, cx, "it is");
    // Enter: the composer has the keys (insert mode), then the row is clicked.
    cx.simulate_keystrokes("enter");
    sent(&wb, cx);
    click_on(cx, "about-text");
    cx.simulate_input(" half");
    // Any event re-runs the model's focus rule; the open field keeps the keys.
    turn_ends(&wb, cx, described("it is", Author::Owner));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert!(editing(&wb, cx), "the field stays open");
    assert!(sent(&wb, cx).is_empty(), "nothing is saved half-typed");
    cx.simulate_input(" typed");
    cx.simulate_keystrokes("enter");
    assert_eq!(sent(&wb, cx), vec![update("it is half typed")]);
}

#[gpui::test]
fn a_press_inside_a_window_but_outside_the_field_saves_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_about(cx);
    describe(&wb, cx, "it is");
    click_on(cx, "about-text");
    cx.simulate_input(" mine");
    // The chat's messages: the window takes the press, the field still loses it.
    let field = wb.read_with(cx, |t, cx| {
        t.about_edit.as_ref().unwrap().editor.read(cx).bounds
    });
    let body = wb.read_with(cx, |t, _| {
        t.anchors.borrow()[&crate::chat::window::Anchor::Body(1)]
    });
    let at = point(body.center().x, body.bottom() - px(30.));
    assert!(!field.contains(&at) && body.contains(&at));
    click(cx, at);
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert!(!editing(&wb, cx));
    assert_eq!(sent(&wb, cx), vec![update("it is mine")]);
}

#[gpui::test]
fn shift_press_in_the_field_selects_and_does_not_pan(cx: &mut TestAppContext) {
    let (wb, cx) = open_about(cx);
    describe(&wb, cx, "some");
    click_on(cx, "about-text");
    cx.simulate_input(" words");
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let field = wb.read_with(cx, |t, cx| {
        t.about_edit.as_ref().unwrap().editor.read(cx).bounds
    });
    assert!(field.size.width > px(0.), "the field was painted");
    let pan0 = wb.read_with(cx, |t, _| t.camera.pan);
    let shift = Modifiers::shift();
    let from = field.center();
    let to = from + point(px(30.), px(0.));
    cx.simulate_mouse_down(from, MouseButton::Left, shift);
    cx.simulate_mouse_move(to, MouseButton::Left, shift);
    cx.simulate_mouse_up(to, MouseButton::Left, shift);
    assert_eq!(wb.read_with(cx, |t, _| t.camera.pan), pan0);
    assert!(editing(&wb, cx), "a press in the field keeps it open");
}

#[gpui::test]
fn a_description_with_newlines_shows_on_one_line(cx: &mut TestAppContext) {
    let (wb, cx) = open_about(cx);
    let one_line = |cx: &mut VisualTestContext| {
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        cx.debug_bounds("about-text").expect("the row").size.height
    };
    describe(&wb, cx, "one");
    let single = one_line(cx);
    turn_ends(&wb, cx, described("one\ntwo\nthree", Author::Owner));
    assert_eq!(
        row(&wb, cx).as_deref(),
        Some("one\ntwo\nthree"),
        "the stored text is kept"
    );
    assert_eq!(one_line(cx), single, "drawn on one line");
}

#[gpui::test]
fn a_tall_field_stops_growing_and_scrolls(cx: &mut TestAppContext) {
    let (wb, cx) = open_about(cx);
    describe(&wb, cx, "first");
    click_on(cx, "about-text");
    let lines = |cx: &mut VisualTestContext, n: usize| {
        paste(cx, &"line\n".repeat(n - 1));
        cx.simulate_input("line");
        cx.simulate_keystrokes("shift-enter");
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        cx.debug_bounds("about-form").expect("the form").size.height
    };
    let short = lines(cx, 2);
    let tall = lines(cx, 10);
    assert!(tall > short, "it grew: {short} to {tall}");
    let taller = lines(cx, 12);
    assert!(editing(&wb, cx));
    assert_eq!(taller, tall, "capped: more lines scroll inside the field");
}
