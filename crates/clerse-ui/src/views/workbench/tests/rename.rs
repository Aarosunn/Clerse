use super::*;

#[gpui::test]
fn double_clicking_a_viewer_title_renames_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_viewer(cx);
    let id = crate::derive::pinned_win(0);
    let title = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            t.scene
                .windows
                .iter()
                .find(|w| w.id == id)
                .unwrap()
                .title
                .clone()
        })
    };
    let old = title(cx);
    let at = |cx: &mut VisualTestContext| {
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        cx.debug_bounds("win-title")
            .expect("the title is drawn")
            .center()
    };
    let p = at(cx);
    double_click(cx, p);
    assert!(
        wb.read_with(cx, |t, _| t.renaming.is_some()),
        "the field opens"
    );
    assert!(
        cx.debug_bounds(Box::leak(format!("rename-{id}").into_boxed_str()))
            .is_some()
    );
    // The text is selected: typing replaces it. Esc cancels.
    cx.simulate_input("Esc me");
    cx.simulate_keystrokes("escape");
    assert!(wb.read_with(cx, |t, _| t.renaming.is_none()));
    assert_eq!(title(cx), old, "Esc keeps the old name");
    // Again: Enter saves.
    let p = at(cx);
    double_click(cx, p);
    cx.simulate_input("Spec notes");
    cx.simulate_keystrokes("enter");
    assert_eq!(title(cx), "Spec notes");
    // Again, blank, then a click away: the name stays.
    let p = at(cx);
    double_click(cx, p);
    cx.simulate_keystrokes("backspace");
    click(cx, point(px(5.), px(700.)));
    assert!(wb.read_with(cx, |t, _| t.renaming.is_none()));
    assert_eq!(title(cx), "Spec notes", "blank keeps the old name");
}

#[gpui::test]
fn a_chat_is_renamed_by_double_click_or_e_and_the_name_goes_to_the_daemon(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    sent(&wb, cx);
    let rename = |root: i64, t: &str| Call::ChatUpdate {
        node_id: root,
        title: Some(t.into()),
        description: None,
        by: clerse_protocol::Author::Owner,
        starred: None,
        collection: None,
        state: None,
    };
    // Double click on the chat's title.
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let p = cx.debug_bounds("win-title").expect("title").center();
    double_click(cx, p);
    assert!(wb.read_with(cx, |t, _| t.renaming.is_some()), "field opens");
    cx.simulate_input("Parser work");
    cx.simulate_keystrokes("enter");
    assert_eq!(sent(&wb, cx), vec![rename(1, "Parser work")]);
    // `e` opens the same field for the selected chat; Esc leaves it alone.
    cx.simulate_keystrokes("e");
    assert!(wb.read_with(cx, |t, _| t.renaming.is_some()), "e opens it");
    cx.simulate_input("Other");
    cx.simulate_keystrokes("escape");
    assert!(sent(&wb, cx).is_empty());
    cx.simulate_keystrokes("e");
    cx.simulate_input("Second name");
    cx.simulate_keystrokes("enter");
    assert_eq!(sent(&wb, cx), vec![rename(1, "Second name")]);
}

#[gpui::test]
fn typing_in_the_rename_field_never_reaches_the_model(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_viewer(cx);
    incoming(&wb, cx, request("r1", 1));
    sent(&wb, cx);
    let id = crate::derive::pinned_win(0);
    let state = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let m = &t.live_ref().unwrap().model;
            (m.mode, m.view)
        })
    };
    let before = state(&wb, cx);
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let p = cx.debug_bounds("win-title").unwrap().center();
    double_click(cx, p);
    assert!(wb.read_with(cx, |t, _| t.renaming.is_some()));
    // y answers a request, f forks, r opens the Reader, i enters Insert.
    cx.simulate_input("fry i");
    assert!(sent(&wb, cx).is_empty(), "no Call from typing a name");
    assert_eq!(state(&wb, cx), before, "mode and view unchanged");
    cx.simulate_keystrokes("enter");
    let title = wb.read_with(cx, |t, _| {
        t.scene
            .windows
            .iter()
            .find(|w| w.id == id)
            .unwrap()
            .title
            .clone()
    });
    assert_eq!(title, "fry i");
}

/// A Viewer with its title field open (double click); the field's selector bounds.
fn open_field(
    cx: &mut TestAppContext,
) -> (
    Entity<Workbench>,
    &mut VisualTestContext,
    WinId,
    gpui::Bounds<Pixels>,
) {
    let (wb, cx) = open_with_viewer(cx);
    let id = crate::derive::pinned_win(0);
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let p = cx.debug_bounds("win-title").unwrap().center();
    double_click(cx, p);
    assert!(wb.read_with(cx, |t, _| t.renaming.is_some()));
    let b = cx
        .debug_bounds(Box::leak(format!("rename-{id}").into_boxed_str()))
        .unwrap();
    (wb, cx, id, b)
}

fn title_of(wb: &Entity<Workbench>, cx: &mut VisualTestContext, id: WinId) -> String {
    wb.read_with(cx, |t, _| {
        t.scene
            .windows
            .iter()
            .find(|w| w.id == id)
            .unwrap()
            .title
            .clone()
    })
}

#[gpui::test]
fn pressing_inside_the_field_after_a_double_click_does_not_drag_the_window(
    cx: &mut TestAppContext,
) {
    let (wb, cx, id, b) = open_field(cx);
    assert!(
        wb.read_with(cx, |t, _| t.win_drag.is_none()
            && !t.live_ref().unwrap().ui.focus),
        "no drag armed, no focus mode"
    );
    let before = rect_of(&wb, cx, id);
    let m = Modifiers::default();
    let at = b.center();
    cx.simulate_mouse_down(at, MouseButton::Left, m);
    cx.simulate_mouse_move(at + point(px(60.), px(-40.)), Some(MouseButton::Left), m);
    cx.simulate_mouse_up(at + point(px(60.), px(-40.)), MouseButton::Left, m);
    cx.run_until_parked();
    assert_eq!(rect_of(&wb, cx, id), before, "the Viewer did not move");
}

#[gpui::test]
fn a_name_typed_then_a_click_away_is_saved(cx: &mut TestAppContext) {
    let (wb, cx, id, _) = open_field(cx);
    cx.simulate_input("Kept");
    click(cx, point(px(5.), px(700.)));
    assert!(wb.read_with(cx, |t, _| t.renaming.is_none()));
    assert_eq!(title_of(&wb, cx, id), "Kept", "a click away saves");
}

#[gpui::test]
fn losing_focus_saves_the_name(cx: &mut TestAppContext) {
    let (wb, cx, id, _) = open_field(cx);
    cx.simulate_input("Blurred");
    cx.update(|w, _| w.activate_window());
    cx.run_until_parked();
    assert!(
        wb.read_with(cx, |t, _| t.renaming.is_some()),
        "activating the window keeps the field"
    );
    wb.update_in(cx, |t, w, _| w.focus(&t.focus));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert!(wb.read_with(cx, |t, _| t.renaming.is_none()));
    assert_eq!(title_of(&wb, cx, id), "Blurred");
}

#[gpui::test]
fn the_field_padding_is_inside_the_field_and_shift_press_in_it_does_not_pan(
    cx: &mut TestAppContext,
) {
    let (wb, cx, _, b) = open_field(cx);
    let pad = b.origin + point(px(-3.), b.size.height / 2.);
    click(cx, pad);
    assert!(
        wb.read_with(cx, |t, _| t.renaming.is_some()),
        "a press on the padding keeps it open"
    );
    let shift = Modifiers::shift();
    cx.simulate_event(gpui::MouseDownEvent {
        button: MouseButton::Left,
        position: b.center(),
        modifiers: shift,
        click_count: 1,
        first_mouse: false,
    });
    assert!(
        wb.read_with(cx, |t, _| t.drag.is_none() && t.renaming.is_some()),
        "no pan starts in the field"
    );
    // Shift-press on bare canvas saves it (the pan starts too).
    cx.simulate_event(gpui::MouseDownEvent {
        button: MouseButton::Left,
        position: point(px(5.), px(700.)),
        modifiers: shift,
        click_count: 1,
        first_mouse: false,
    });
    assert!(wb.read_with(cx, |t, _| t.renaming.is_none()));
}

#[gpui::test]
fn a_daemon_message_does_not_steal_focus_from_the_field_in_insert(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_viewer(cx);
    cx.simulate_keystrokes("i");
    assert!(wb.read_with(cx, |t, _| t.live_ref().unwrap().model.mode == Mode::Insert));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let p = cx.debug_bounds("win-title").unwrap().center();
    double_click(cx, p);
    assert!(wb.read_with(cx, |t, _| t.renaming.is_some()));
    // (Blur only fires in an active window.)
    cx.update(|w, _| w.activate_window());
    incoming(
        &wb,
        cx,
        Incoming::msg(ServerMsg::event(Event::AssistantDelta {
            node_id: 2,
            text: "x".into(),
        })),
    );
    let field_focused = wb.update_in(cx, |t, w, cx| {
        t.renaming
            .as_ref()
            .is_some_and(|f| f.input.read(cx).focus.is_focused(w))
    });
    assert!(field_focused, "the field keeps the focus");
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert!(
        wb.read_with(cx, |t, _| t.renaming.is_some()),
        "the field stays open"
    );
    cx.simulate_keystrokes("enter");
    let in_composer = wb.update_in(cx, |t, w, cx| t.input.read(cx).focus.is_focused(w));
    assert!(in_composer, "focus returns to the composer in Insert");
}
