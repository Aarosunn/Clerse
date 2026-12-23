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
        draw(cx);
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
        tab_named: Some(true),
        description: None,
        by: clerse_protocol::Author::Owner,
        collection: None,
        state: None,
    };
    // Double click on the chat's title.
    draw(cx);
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
    draw(cx);
    let p = cx.debug_bounds("win-title").unwrap().center();
    double_click(cx, p);
    assert!(wb.read_with(cx, |t, _| t.renaming.is_some()));
    // y answers a request, f forks, i enters Insert.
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
    draw(cx);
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
        wb.read_with(cx, |t, _| t.carrying.is_none()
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
    draw(cx);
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
    draw(cx);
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
            offset: None,
        })),
    );
    let field_focused = wb.update_in(cx, |t, w, cx| {
        t.renaming
            .as_ref()
            .is_some_and(|f| f.input.read(cx).focus.is_focused(w))
    });
    assert!(field_focused, "the field keeps the focus");
    draw(cx);
    assert!(
        wb.read_with(cx, |t, _| t.renaming.is_some()),
        "the field stays open"
    );
    cx.simulate_keystrokes("enter");
    let in_composer = wb.update_in(cx, |t, w, cx| t.input.read(cx).focus.is_focused(w));
    assert!(in_composer, "focus returns to the composer in Insert");
}

/// The `ChatUpdate` titles sent since the last call; the daemon answers each, and it comes back as
/// the daemon would send it.
fn names_sent(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<(i64, String)> {
    let (mut names, mut tabs) = (vec![], vec![]);
    for c in sent(wb, cx) {
        if let Call::ChatUpdate {
            node_id,
            title: Some(t),
            tab_named,
            ..
        } = &c
        {
            names.push((*node_id, t.clone()));
            tabs.push(*tab_named);
            answer(wb, cx, &c, Ok(json!(null)));
        }
    }
    for ((id, t), tab) in names.iter().zip(tabs) {
        let mut n = wb.read_with(cx, |t, _| {
            let m = &t.live_ref().unwrap().model;
            m.nodes.iter().find(|n| n.id == *id).unwrap().clone()
        });
        n.content.title = Some(t.clone()).filter(|t| !t.is_empty());
        n.content.tab_named = tab.unwrap_or(n.content.tab_named);
        let e = Event::NodeUpdated { node: n };
        incoming(wb, cx, Incoming::msg(ServerMsg::event(e)));
    }
    draw(cx);
    names
}

fn answer(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    call: &Call,
    result: Result<serde_json::Value, clerse_protocol::RpcError>,
) {
    wb.update(cx, |t, cx| {
        let l = t.live_mut().unwrap();
        l.model.on_response(call, result);
        l.dirty = true;
        cx.notify();
    });
    cx.run_until_parked();
}

/// Whether chat 1's own tab shows its name (else "Chat").
fn tab_named(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> bool {
    wb.read_with(cx, |t, cx| t.windows[&1].read(cx).named)
}

/// Where the field is open, once it is drawn there.
fn field_at(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Option<FieldAt> {
    draw(cx);
    let at = wb.read_with(cx, |t, _| t.renaming.as_ref().map(|f| f.at))?;
    let tag = match at {
        FieldAt::Window => "rename-1",
        FieldAt::Section(_) => "section-rename",
        FieldAt::Crumb => "crumb-rename",
    };
    assert!(cx.debug_bounds(tag).is_some(), "{tag} is drawn");
    Some(at)
}

/// `3064c138`: the field opens in the Chat tab; from then on the tab shows the name and follows
/// it, and undo brings "Chat" back.
#[gpui::test]
fn the_chat_tab_says_chat_until_it_is_named_there(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    draw(cx);
    assert!(!tab_named(&wb, cx));
    let tab = cx.debug_bounds("win-title").expect("the tab's name");
    double_click(cx, tab.center());
    assert_eq!(field_at(&wb, cx), Some(FieldAt::Window));
    // As long as a name gets, it ends before the tab's slope and the window's buttons.
    paste(cx, &"long ".repeat(39));
    cx.simulate_input("long ");
    draw(cx);
    let field = cx.debug_bounds("rename-1").unwrap();
    let buttons = cx.debug_bounds("win-max-frame-1").unwrap();
    assert!(field.right() < buttons.left(), "{field:?} {buttons:?}");
    cx.simulate_keystrokes("escape");
    assert!(names_sent(&wb, cx).is_empty() && !tab_named(&wb, cx));

    double_click(cx, tab.center());
    cx.simulate_input("Planner");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(!tab_named(&wb, cx), "not before the daemon has it");
    assert_eq!(names_sent(&wb, cx), [(1, "Planner".to_string())]);
    assert!(tab_named(&wb, cx));
    // Named elsewhere it follows.
    let section = cx.debug_bounds("section-title").unwrap().center();
    double_click(cx, section);
    assert_eq!(field_at(&wb, cx), Some(FieldAt::Section(1)));
    cx.simulate_input("Parser");
    cx.simulate_keystrokes("enter");
    assert_eq!(names_sent(&wb, cx), [(1, "Parser".to_string())]);
    assert!(tab_named(&wb, cx));
    cx.simulate_keystrokes("u");
    assert_eq!(names_sent(&wb, cx), [(1, "Planner".to_string())]);
    assert!(tab_named(&wb, cx));
    cx.simulate_keystrokes("u");
    assert_eq!(names_sent(&wb, cx), [(1, String::new())], "as before");
    assert!(!tab_named(&wb, cx), "Chat again");
    cx.simulate_keystrokes("ctrl-r");
    assert_eq!(names_sent(&wb, cx), [(1, "Planner".to_string())]);
    assert!(tab_named(&wb, cx));
    // The UI keeps none of it: a cleared chat starts over because the daemon says so.
    wb.update(cx, |t, cx| {
        let l = t.live_mut().unwrap();
        l.model.nodes[0].content.tab_named = false;
        l.dirty = true;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(!tab_named(&wb, cx), "cleared");
}

/// A branch's name is the daemon's too, so it is there after a restart. Its tab says "Branch" until
/// it is named there, whatever title the daemon gave it.
#[gpui::test]
fn a_branch_is_named_in_its_tab_and_by_the_daemon(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let mut head = heads_branch(node(3, Some(2), Role::User));
    head.content.title = Some("Auto title".into());
    let ev = ServerMsg::event(Event::NodeCreated { node: head });
    incoming(&wb, cx, Incoming::msg(ev));
    draw(cx);
    let tab = |cx: &mut VisualTestContext| {
        draw(cx);
        let named = wb.read_with(cx, |t, cx| t.windows[&3].read(cx).named);
        (title_of(&wb, cx, 3), named)
    };
    assert_eq!(tab(cx), ("Branch".into(), false));
    wb.update_in(cx, |t, w, cx| t.start_rename(3, w, cx));
    cx.simulate_input("Table");
    cx.simulate_keystrokes("enter");
    assert_eq!(names_sent(&wb, cx), [(3, "Table".to_string())]);
    assert_eq!(tab(cx), ("Table".into(), true));
    cx.simulate_keystrokes("u");
    assert_eq!(names_sent(&wb, cx), [(3, "Auto title".to_string())]);
    assert_eq!(tab(cx), ("Branch".into(), false));
}

/// The daemon refuses the name: the Chat tab still says "Chat", and there is nothing to undo.
#[gpui::test]
fn a_refused_name_leaves_the_chat_tab_alone(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    sent(&wb, cx);
    draw(cx);
    let tab = cx.debug_bounds("win-title").unwrap().center();
    double_click(cx, tab);
    cx.simulate_input("Planner");
    cx.simulate_keystrokes("enter");
    let calls = sent(&wb, cx);
    let [call @ Call::ChatUpdate { .. }] = &calls[..] else {
        panic!("{calls:?}")
    };
    let no = clerse_protocol::RpcError {
        code: clerse_protocol::ErrorCode::Internal,
        message: "no".into(),
    };
    answer(&wb, cx, call, Err(no));
    draw(cx);
    assert!(!tab_named(&wb, cx));
    // The name is in its field again.
    let typed = wb.read_with(cx, |t, cx| {
        let f = t.renaming.as_ref()?;
        Some(f.input.read(cx).content.to_string())
    });
    assert_eq!(typed.as_deref(), Some("Planner"));
    cx.simulate_keystrokes("escape u");
    assert!(sent(&wb, cx).is_empty(), "nothing to undo");
}

/// A chat's name typed without a daemon shows at once, and goes out when there is one.
#[gpui::test]
fn a_chats_name_typed_offline_goes_out_later(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    sent(&wb, cx);
    draw(cx);
    let tab = cx.debug_bounds("win-title").unwrap().center();
    double_click(cx, tab);
    cx.simulate_input("Planner");
    let model = |cx: &mut VisualTestContext, f: &dyn Fn(&mut Model)| {
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                f(&mut l.model);
                l.dirty = true;
            })
        });
        draw(cx);
    };
    model(cx, &|m| m.on_disconnected("gone"));
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert!(wb.read_with(cx, |t, _| t.renaming.is_none()));
    assert_eq!(title_of(&wb, cx, 1), "Planner");
    assert!(sent(&wb, cx).is_empty());
    let status = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
    assert_eq!(
        status,
        "not connected — it goes out when the daemon is back"
    );

    let nodes = json!([node(1, None, Role::User), node(2, Some(1), Role::Assistant)]);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_connected();
            let list = Call::NodeList { project_id: 1 };
            let next = l.model.on_response(&list, Ok(nodes));
            l.send_all(next);
        })
    });
    draw(cx);
    assert_eq!(title_of(&wb, cx, 1), "Planner");
    let mut names = names_sent(&wb, cx);
    names.dedup();
    assert_eq!(names, [(1, "Planner".to_string())]);
}

/// The daemon went away while the name of a card was typed: Enter keeps the field and the text, and
/// saves it once the daemon is back. Esc still cancels.
#[gpui::test]
fn a_cards_name_typed_offline_stays_in_its_field(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_views(cx);
    sent(&wb, cx);
    let card = crate::viewer::view_win(1);
    let open = |cx: &mut VisualTestContext| {
        wb.update_in(cx, |t, w, cx| t.start_rename(card, w, cx));
        draw(cx);
    };
    open(cx);
    cx.simulate_input("Planner");
    let online = |cx: &mut VisualTestContext, on| {
        wb.update(cx, |t, _| t.live_mut().unwrap().model.connected = on)
    };
    let typed = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, cx| {
            let f = t.renaming.as_ref()?;
            Some(f.input.read(cx).content.to_string())
        })
    };
    online(cx, false);
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert_eq!(typed(cx).as_deref(), Some("Planner"));
    assert!(sent(&wb, cx).is_empty());
    let status = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
    assert_eq!(status, "not connected");
    online(cx, true);
    cx.simulate_keystrokes("enter");
    assert_eq!(typed(cx), None);
    let calls = sent(&wb, cx);
    assert!(
        matches!(&calls[..], [Call::ViewUpdate { view_id: 1, item: Some(i), .. }] if i.title == "Planner"),
        "{calls:?}"
    );

    open(cx);
    cx.simulate_input("Other");
    online(cx, false);
    cx.simulate_keystrokes("enter escape");
    assert_eq!(typed(cx), None, "cancelled");
}

/// A name being typed stays open, and typed, while its window or section is panned off screen.
#[gpui::test]
fn panning_a_name_field_off_screen_keeps_it_open(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.update(|w, _| w.activate_window());
    for title in ["win-title", "section-title"] {
        draw(cx);
        sent(&wb, cx);
        let at = cx.debug_bounds(title).unwrap().center();
        double_click(cx, at);
        cx.simulate_input("Half a na");
        let pan = wb.update(cx, |t, cx| {
            let old = t.camera.pan;
            t.camera.pan = point(-20000., -20000.);
            cx.notify();
            old
        });
        // The frame it leaves in, and the one its focus would be found gone in. Its window is
        // only moved in both.
        for _ in 0..2 {
            cx.run_until_parked();
            wb.update(cx, |_, cx| cx.notify());
        }
        cx.run_until_parked();
        assert!(sent(&wb, cx).is_empty(), "{title}: nothing saved");
        cx.simulate_input("me");
        let typed = wb.read_with(cx, |t, cx| {
            let f = t.renaming.as_ref();
            f.map(|f| f.input.read(cx).content.to_string())
        });
        assert_eq!(typed.as_deref(), Some("Half a name"), "{title}");
        cx.simulate_keystrokes("escape");
        wb.update(cx, |t, _| t.camera.pan = pan);
    }
}

/// `3064c138`: the crumb edits the chat's name in place, also while a branch is selected.
#[gpui::test]
fn the_crumb_renames_the_chat_in_the_crumb(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        for n in [node(3, Some(2), Role::User), node(5, Some(2), Role::User)] {
            l.model.apply(Event::NodeCreated { node: n });
        }
        l.model.select(Some(5));
        l.dirty = true;
        t.frozen_ms = Some(0.);
    });
    draw(cx);
    assert_eq!(wb.read_with(cx, |t, _| t.scene.selected), Some(5));
    let at = cx.debug_bounds("crumb-title").unwrap().center();
    double_click(cx, at);
    assert_eq!(field_at(&wb, cx), Some(FieldAt::Crumb));
    // A press in it places the caret; one beside it saves.
    cx.simulate_input("Whole chat");
    draw(cx);
    let inside = cx.debug_bounds("crumb-rename").unwrap().center();
    click(cx, inside);
    assert_eq!(field_at(&wb, cx), Some(FieldAt::Crumb));
    click(cx, point(px(5.), px(700.)));
    assert_eq!(names_sent(&wb, cx), [(1, "Whole chat".to_string())]);
    assert!(!tab_named(&wb, cx), "the Chat tab was not named");
}

#[gpui::test]
fn a_name_kept_in_the_ui_is_undone(cx: &mut TestAppContext) {
    let (wb, cx, id, _) = open_field(cx);
    let old = title_of(&wb, cx, id);
    cx.simulate_input("Notes");
    cx.simulate_keystrokes("enter");
    assert_eq!(title_of(&wb, cx, id), "Notes");
    cx.simulate_keystrokes("u");
    draw(cx);
    assert_eq!(title_of(&wb, cx, id), old);
}
