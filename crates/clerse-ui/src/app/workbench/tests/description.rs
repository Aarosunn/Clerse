//! A chat's description row: click it, write, and what reaches the daemon.

use super::*;
use clerse_protocol::{Author, ChatDescribed, ErrorCode, RpcError};

fn update(description: &str) -> Call {
    Call::ChatUpdate {
        node_id: 1,
        title: None,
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

/// A live canvas in an active window (the field's blur only runs in one).
fn open_about(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.update(|w, _| w.activate_window());
    (wb, cx)
}

fn editing(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> bool {
    wb.read_with(cx, |t, _| t.about_edit.is_some())
}

/// The shown row: its text and its note (None: not drawn).
fn row(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> (String, Option<&'static str>) {
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    wb.read_with(cx, |t, _| {
        let a = t.scene.windows[0]
            .about
            .clone()
            .expect("a chat with messages has the row");
        (a.label().to_owned(), a.note())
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
    assert_eq!(row(&wb, cx), ("Add a description".into(), None));
    click_on(cx, "about-text");
    assert!(editing(&wb, cx), "a click opens the field");
    assert!(cx.debug_bounds("about-form").is_some());
    // Esc cancels; what was typed is dropped.
    // Letters the canvas binds (i, e) are text here.
    cx.simulate_input("Not this");
    cx.simulate_keystrokes("escape");
    assert!(!editing(&wb, cx));
    assert!(sent(&wb, cx).is_empty());
    // Enter saves the owner's text, trimmed.
    click_on(cx, "about-text");
    cx.simulate_input(" Daemon notes ");
    cx.simulate_keystrokes("enter");
    assert!(!editing(&wb, cx));
    assert_eq!(sent(&wb, cx), vec![update("Daemon notes")]);
}

#[gpui::test]
fn shift_enter_is_a_newline_and_leaving_the_field_saves(cx: &mut TestAppContext) {
    let (wb, cx) = open_about(cx);
    sent(&wb, cx);
    click_on(cx, "about-text");
    cx.simulate_input("one");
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
    sent(&wb, cx);
    click_on(cx, "about-text");
    cx.simulate_input(&"a".repeat(230));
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
    sent(&wb, cx);
    click_on(cx, "about-text");
    cx.simulate_input("typed, then handed over");
    click_on(cx, "about-hand");
    assert!(!editing(&wb, cx));
    assert_eq!(
        sent(&wb, cx),
        vec![Call::ChatDescribe { node_id: 1 }],
        "the typed text is not saved: Claude is asked"
    );
    assert_eq!(
        row(&wb, cx),
        ("Add a description".into(), Some("Claude will rewrite"))
    );
    assert!(cx.debug_bounds("about-note").is_some());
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
    assert_eq!(
        row(&wb, cx),
        ("Why the replay drops lines".into(), Some("by Claude"))
    );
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
    assert_eq!(row(&wb, cx), ("mine".into(), None));
    let status = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
    assert!(status.contains("kept"), "{status}");
}
