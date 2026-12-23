//! Under a message of yours (C18, ADR 0024): hover shows retry / edit / copy / branch; retry and a
//! saved edit reach the daemon as `turn.resend`, whose turn takes the old one's place.

use super::*;

/// A live canvas whose message 1 says something (an empty message draws no bubble), in a
/// 1600 x 1000 active window.
pub(super) fn open_said(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    cx.update(crate::app::bind_keys);
    let mut m = live_model();
    m.nodes[0].content.text = "Make the timeout configurable".into();
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.update(|w, _| w.activate_window());
    cx.run_until_parked();
    camera_saved(&wb, cx);
    (wb, cx)
}

/// Where node `n` is drawn: (window, item).
fn at(wb: &Entity<Workbench>, cx: &mut VisualTestContext, n: NodeId) -> (WinId, usize) {
    draw(cx);
    wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        *l.node_of_item.iter().find(|(_, v)| **v == n).unwrap().0
    })
}

/// A message editor is open. (Not `debug_bounds`: gpui never clears that map, so an element
/// drawn once keeps its entry after it is gone.)
fn editing(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> bool {
    wb.read_with(cx, |t, _| t.msg_edit.is_some())
}

/// Move the pointer onto user message `n`.
pub(super) fn hover(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    n: NodeId,
) -> (WinId, usize) {
    let (w, i) = at(wb, cx, n);
    let b = cx
        .debug_bounds(sel(format!("msg-{w}-{i}")))
        .expect("the message is drawn");
    cx.simulate_mouse_move(b.center(), None, Modifiers::default());
    cx.run_until_parked();
    (w, i)
}

/// The pill on window 1's first message: `n/N`, or None without one.
fn pill(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Option<String> {
    draw(cx);
    wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == 1)?;
        match &w.body {
            Body::Thread { items, .. } => match items.first() {
                Some(Item::User { attempts, .. }) => attempts.first().map(|a| a.label()),
                _ => None,
            },
            _ => None,
        }
    })
}

fn drawn(wb: &Entity<Workbench>, cx: &mut VisualTestContext, n: NodeId) -> bool {
    wb.read_with(cx, |t, _| {
        t.live_ref()
            .unwrap()
            .node_of_item
            .iter()
            .any(|(k, v)| k.0 == 1 && *v == n)
    })
}

/// The daemon's events that put attempt `to` in the place of `from`, both attempts at message 1.
fn stands(wb: &Entity<Workbench>, cx: &mut VisualTestContext, from: NodeId, to: NodeId) {
    for (id, replaced) in [(from, true), (to, false)] {
        let mut n = wb.read_with(cx, |t, _| {
            let m = &t.live_ref().unwrap().model;
            m.nodes.iter().find(|n| n.id == id).unwrap().clone()
        });
        n.content.replaced = replaced;
        incoming(
            wb,
            cx,
            Incoming::msg(ServerMsg::event(Event::NodeUpdated { node: n })),
        );
    }
    draw(cx);
}

/// The daemon's answer to the retry of node 1: attempt 3 (a root, `resend_of` 1) and its reply 4.
fn retried(wb: &Entity<Workbench>, cx: &mut VisualTestContext, reply: clerse_protocol::NodeStatus) {
    let mut user = node(3, None, Role::User);
    user.content.text = "Make the timeout configurable".into();
    user.content.resend_of = Some(1);
    let mut answer = node(4, Some(3), Role::Assistant);
    answer.status = reply;
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_response(
                &Call::TurnResend {
                    node_id: 1,
                    prompt: None,
                    options: Default::default(),
                },
                Ok(json!({"user_node": user, "assistant_node": answer})),
            );
            l.dirty = true;
        })
    });
    cx.run_until_parked();
    stands(wb, cx, 1, 3);
}

#[gpui::test]
fn hover_shows_retry_and_the_new_turn_takes_the_old_ones_place(cx: &mut TestAppContext) {
    let (wb, cx) = open_said(cx);
    let (w, i) = at(&wb, cx, 1);
    assert!(
        cx.debug_bounds(sel(format!("retry-{w}-{i}"))).is_none(),
        "hidden until the pointer is on the message"
    );
    assert_eq!(pill(&wb, cx), None, "one attempt: no pill");
    hover(&wb, cx, 1);
    for b in ["retry", "edit", "copy"] {
        assert!(
            cx.debug_bounds(sel(format!("{b}-{w}-{i}"))).is_some(),
            "{b}"
        );
    }
    click_on(cx, sel(format!("retry-{w}-{i}")));
    assert_eq!(
        sent(&wb, cx),
        vec![Call::TurnResend {
            node_id: 1,
            prompt: None,
            options: Default::default(),
        }]
    );
    // The new attempt is shown in the old one's place, in the same window. No pill: a retry is
    // no version of the message.
    retried(&wb, cx, clerse_protocol::NodeStatus::Done);
    assert_eq!(pill(&wb, cx), None);
    assert!(drawn(&wb, cx, 4) && !drawn(&wb, cx, 2));
    let threads = wb.read_with(cx, |t, _| {
        (t.scene.windows.iter())
            .filter(|w| w.kind == crate::canvas::scene::WinKind::Thread)
            .count()
    });
    assert_eq!(threads, 1, "no extra window for the old attempt");
    // `turn.restore` (undo): the first attempt and its answer are back.
    stands(&wb, cx, 3, 1);
    assert!(drawn(&wb, cx, 2) && !drawn(&wb, cx, 4));
    assert!(sent(&wb, cx).is_empty());
}

/// The branch button opens an empty window with the message's text in its box, also while the
/// chat's turn runs. Nothing is sent until the user does, and undo takes the window back.
#[gpui::test]
fn the_branch_button_makes_a_branch_beside_the_message(cx: &mut TestAppContext) {
    let (wb, cx) = open_said(cx);
    wb.update(cx, |t, cx| {
        t.live_mut().unwrap().model.nodes[1].status = clerse_protocol::NodeStatus::Streaming;
        t.input.update(cx, |i, _| i.fill("half a thought".into()));
    });
    let options = wb.update(cx, |t, _| {
        // The window's own pick, not what its messages asked for.
        t.controls.seed(
            1,
            clerse_protocol::TurnOptions {
                model: Some("opus".into()),
                effort: Some("low".into()),
                ..Default::default()
            },
        );
        t.controls.options(1)
    });
    assert_eq!(options.model.as_deref(), Some("opus"));
    let (w, i) = hover(&wb, cx, 1);
    click_on(cx, sel(format!("branch-{w}-{i}")));
    assert!(!editing(&wb, cx));
    let made = Call::BranchCreate {
        project_id: 1,
        parent_id: None,
        message_id: Some(1),
        options,
    };
    assert_eq!(sent(&wb, cx), std::slice::from_ref(&made));
    let mut head = heads_branch(node(5, None, Role::User));
    head.status = clerse_protocol::NodeStatus::Draft;
    head.content.branch_of = Some(1);
    let answer = |cx: &mut VisualTestContext, call: &Call, value: serde_json::Value| {
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                assert_eq!(l.model.on_response(call, Ok(value)), []);
                l.dirty = true;
            })
        });
        draw(cx);
    };
    let boxed = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, cx| {
            let e = t.input.read(cx);
            (t.composer_win, e.text().to_string(), e.caret())
        })
    };
    let text = "Make the timeout configurable";
    answer(cx, &made, json!(head));
    assert_eq!(boxed(cx), (Some(5), text.into(), text.len()));
    assert_eq!(sent(&wb, cx), []);
    // The box has the keys: what is typed changes the message.
    cx.simulate_input(" now");
    assert_eq!(boxed(cx).1, format!("{text} now"));

    // Undo: the window goes, and the chat's own unsent text is in its box.
    let step = |cx: &mut VisualTestContext, back: bool| {
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                let calls = if back { l.model.undo() } else { l.model.redo() };
                l.send_all(calls);
            })
        });
        sent(&wb, cx)
    };
    assert_eq!(step(cx, true), [Call::NodeDelete { node_id: 5 }]);
    let gone = Event::NodeDeleted { node_id: 5 };
    incoming(&wb, cx, Incoming::msg(ServerMsg::event(gone)));
    draw(cx);
    assert_eq!(boxed(cx).0, Some(1));
    assert_eq!(boxed(cx).1, "half a thought");
    // Redo: back, with what was typed.
    let back = Call::NodeRestore { node_id: 5 };
    assert_eq!(step(cx, false), std::slice::from_ref(&back));
    answer(cx, &back, json!([head]));
    wb.update(cx, |t, cx| {
        let l = t.live_mut().unwrap();
        l.model.select(Some(5));
        l.dirty = true;
        cx.notify();
    });
    draw(cx);
    assert_eq!(boxed(cx).1, format!("{text} now"));
}

#[gpui::test]
fn edit_opens_the_bubble_and_enter_sends_the_new_text_in_its_place(cx: &mut TestAppContext) {
    let (wb, cx) = open_said(cx);
    let (w, i) = hover(&wb, cx, 1);
    click_on(cx, sel(format!("edit-{w}-{i}")));
    assert!(
        cx.debug_bounds("edit-form").is_some(),
        "the bubble is an editor"
    );
    // Esc cancels: nothing is sent.
    cx.simulate_keystrokes("escape");
    assert!(cx.debug_bounds("edit-form").is_none());
    assert!(sent(&wb, cx).is_empty());
    // Typed letters are text (the canvas keys stay out), Enter saves.
    hover(&wb, cx, 1);
    click_on(cx, sel(format!("edit-{w}-{i}")));
    cx.simulate_input(" per tool");
    cx.simulate_keystrokes("enter");
    assert!(!editing(&wb, cx));
    assert_eq!(
        sent(&wb, cx),
        vec![Call::TurnResend {
            node_id: 1,
            prompt: Some("Make the timeout configurable per tool".into()),
            options: Default::default(),
        }]
    );
}

#[gpui::test]
fn the_edit_forms_buttons_cancel_and_save(cx: &mut TestAppContext) {
    let (wb, cx) = open_said(cx);
    let (w, i) = hover(&wb, cx, 1);
    click_on(cx, sel(format!("edit-{w}-{i}")));
    cx.simulate_input(" now");
    click_on(cx, "edit-cancel");
    assert!(!editing(&wb, cx));
    assert!(sent(&wb, cx).is_empty());
    hover(&wb, cx, 1);
    click_on(cx, sel(format!("edit-{w}-{i}")));
    cx.simulate_input(" now");
    click_on(cx, "edit-save");
    assert_eq!(
        sent(&wb, cx),
        vec![Call::TurnResend {
            node_id: 1,
            prompt: Some("Make the timeout configurable now".into()),
            options: Default::default(),
        }]
    );
}

/// One turn per window: while its answer runs nothing replaces a message of it. A changed text
/// stays in its editor to be saved later; an unchanged one just closes.
#[gpui::test]
fn while_the_window_answers_retry_and_save_wait_and_the_editor_stays(cx: &mut TestAppContext) {
    let (wb, cx) = open_said(cx);
    let set = |cx: &mut VisualTestContext, status| {
        wb.update(cx, |t, cx| {
            let l = t.live_mut().unwrap();
            l.model.nodes[1].status = status;
            l.dirty = true;
            cx.notify();
        });
        cx.run_until_parked();
    };
    let said = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone())
    };
    set(cx, clerse_protocol::NodeStatus::Streaming);
    let (w, i) = hover(&wb, cx, 1);
    click_on(cx, sel(format!("retry-{w}-{i}")));
    assert_eq!(
        said(cx),
        "one turn at a time: retry once this answer finishes"
    );
    hover(&wb, cx, 1);
    click_on(cx, sel(format!("edit-{w}-{i}")));
    cx.simulate_input(" now");
    cx.simulate_keystrokes("enter");
    assert_eq!(
        said(cx),
        "one turn at a time: save once this answer finishes"
    );
    assert!(editing(&wb, cx));
    assert!(sent(&wb, cx).is_empty());
    set(cx, clerse_protocol::NodeStatus::Done);
    cx.simulate_keystrokes("enter");
    assert!(!editing(&wb, cx));
    assert_eq!(
        sent(&wb, cx),
        [Call::TurnResend {
            node_id: 1,
            prompt: Some("Make the timeout configurable now".into()),
            options: Default::default(),
        }]
    );
}

#[gpui::test]
fn an_attempt_that_is_replaced_while_it_is_edited_closes_its_editor(cx: &mut TestAppContext) {
    let (wb, cx) = open_said(cx);
    retried(&wb, cx, clerse_protocol::NodeStatus::Done);
    let (w, i) = hover(&wb, cx, 3);
    click_on(cx, sel(format!("edit-{w}-{i}")));
    assert!(editing(&wb, cx));
    stands(&wb, cx, 3, 1);
    assert!(
        !editing(&wb, cx),
        "attempt 3 is no longer drawn: nothing to edit"
    );
    assert!(sent(&wb, cx).is_empty());
}

/// The open bubble editor's text.
fn edit_text(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Option<String> {
    wb.read_with(cx, |t, cx| {
        (t.msg_edit.as_ref()).map(|e| e.editor.read(cx).text().to_string())
    })
}

/// Saved while there is no daemon, a changed text stays in its editor and goes out once there is one.
#[gpui::test]
fn an_edit_saved_without_a_daemon_keeps_its_editor_open(cx: &mut TestAppContext) {
    let (wb, cx) = open_said(cx);
    let save = |cx: &mut VisualTestContext| {
        wb.update_in(cx, |t, w, cx| {
            t.finish_msg_edit(clerse_theme::components::EditEnd::Save, w, cx)
        });
        cx.run_until_parked();
    };
    let connected = |on: bool, cx: &mut VisualTestContext| {
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| match on {
                true => drop(l.model.on_connected()),
                false => l.model.on_disconnected("gone"),
            })
        });
        cx.run_until_parked();
    };
    let (w, i) = hover(&wb, cx, 1);
    click_on(cx, sel(format!("edit-{w}-{i}")));
    cx.simulate_input(" again");
    connected(false, cx);
    save(cx);
    let changed = "Make the timeout configurable again";
    assert_eq!(edit_text(&wb, cx).as_deref(), Some(changed));
    let status = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
    assert_eq!(status, "not connected");
    assert!(sent(&wb, cx).is_empty());
    connected(true, cx);
    save(cx);
    assert!(!editing(&wb, cx));
    assert!(matches!(
        &sent(&wb, cx)[..],
        [Call::TurnResend { node_id: 1, prompt: Some(p), .. }] if p == changed
    ));

    // A reply's shown text too.
    let (w, i) = at(&wb, cx, 2);
    wb.update_in(cx, |t, window, cx| t.edit_reply(w, i, window, cx));
    cx.run_until_parked();
    cx.simulate_input("shorter");
    connected(false, cx);
    save(cx);
    assert_eq!(edit_text(&wb, cx).as_deref(), Some("shorter"));
    connected(true, cx);
    save(cx);
    assert!(matches!(
        &sent(&wb, cx)[..],
        [Call::ReplyUpdate { node_id: 2, display_text: Some(t), .. }] if t == "shorter"
    ));
}

/// A piece of reply 4 arrives, to the message after reply 2.
fn piece(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    for (id, parent, role) in [(3, 2, Role::User), (4, 3, Role::Assistant)] {
        let there = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.message(id).is_some());
        if !there {
            let node = said(id, Some(parent), role, "go on");
            incoming(
                wb,
                cx,
                Incoming::msg(ServerMsg::event(Event::NodeCreated { node })),
            );
        }
    }
    let piece = Event::AssistantDelta {
        node_id: 4,
        text: "more".into(),
        offset: None,
    };
    incoming(wb, cx, Incoming::msg(ServerMsg::event(piece)));
}

fn boxed(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
    wb.read_with(cx, |t, cx| t.input.read(cx).text().to_string())
}

/// The composer had the keys before (insert mode): each piece of a reply gave them back to it, and
/// Enter sent there what was typed for the message.
#[gpui::test]
fn a_reply_that_goes_on_leaves_the_keys_in_the_open_editor(cx: &mut TestAppContext) {
    let (wb, cx) = open_said(cx);
    piece(&wb, cx);
    for reply in [false, true] {
        wb.update_in(cx, |t, w, cx| {
            let f = t.input.read(cx).focus.clone();
            w.focus(&f);
            t.with_live(w, cx, |_| {});
        });
        let (w, i) = at(&wb, cx, if reply { 2 } else { 1 });
        wb.update_in(cx, |t, window, cx| match reply {
            true => t.edit_reply(w, i, window, cx),
            false => t.start_msg_edit(w, i, window, cx),
        });
        piece(&wb, cx);
        cx.simulate_input("one ");
        piece(&wb, cx);
        cx.simulate_input("two");
        assert!(edit_text(&wb, cx).unwrap().ends_with("one two"));
        assert_eq!(boxed(&wb, cx), "");
        // Closed, the composer has them again.
        cx.simulate_keystrokes("escape");
        piece(&wb, cx);
        cx.simulate_input("three");
        assert_eq!(boxed(&wb, cx), "three");
        wb.update_in(cx, |t, _, cx| {
            t.input.update(cx, |i, _| i.fill(String::new()))
        });
    }
}

/// Whatever field it is.
#[gpui::test]
fn an_event_takes_the_keys_from_no_other_field(cx: &mut TestAppContext) {
    let (wb, cx) = open_said(cx);
    for mode in [Mode::Insert, Mode::Normal, Mode::Modal] {
        let field = cx.update(|w, cx| {
            let field = cx.focus_handle();
            w.focus(&field);
            field
        });
        wb.update(cx, |t, _| t.live_mut().unwrap().model.mode = mode);
        piece(&wb, cx);
        assert!(cx.update(|w, _| field.is_focused(w)), "{mode:?}");
    }
}

/// An editor that stays behind in another workspace does not keep the keys.
#[gpui::test]
fn another_workspace_does_not_leave_the_keys_in_an_editor_of_the_last(cx: &mut TestAppContext) {
    let (wb, cx) = open_said(cx);
    for mode in [Mode::Insert, Mode::Normal] {
        let nodes = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.nodes.clone());
        let (w, i) = at(&wb, cx, 1);
        wb.update_in(cx, |t, window, cx| {
            t.start_msg_edit(w, i, window, cx);
            t.live_mut().unwrap().model.mode = mode;
        });
        open_workspace(&wb, cx, 2, &[]);
        let (composer, canvas) = wb.update_in(cx, |t, w, cx| {
            let composer = t.input.read(cx).focus.is_focused(w);
            (composer, t.focus.is_focused(w))
        });
        assert!(composer || canvas, "{mode:?}");
        open_workspace(&wb, cx, 1, &nodes);
        wb.update_in(cx, |t, w, cx| {
            t.finish_msg_edit(clerse_theme::components::EditEnd::Cancel, w, cx)
        });
    }
}

/// A new chat asked for while a message is edited: the keys are in the new chat's box.
#[gpui::test]
fn a_new_chat_has_the_keys_though_an_editor_is_open(cx: &mut TestAppContext) {
    let (wb, cx) = open_said(cx);
    let (w, i) = at(&wb, cx, 1);
    wb.update_in(cx, |t, window, cx| t.start_msg_edit(w, i, window, cx));
    wb.update_in(cx, |t, w, cx| t.add_pick(0, w, cx));
    let made = Call::BranchCreate {
        project_id: 1,
        parent_id: None,
        message_id: None,
        options: Default::default(),
    };
    assert!(matches!(sent(&wb, cx)[..], [Call::BranchCreate { .. }]));
    let mut new = node(9, None, Role::User);
    new.status = clerse_protocol::NodeStatus::Draft;
    let new = json!(new);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_response(&made, Ok(new));
        })
    });
    draw(cx);
    let typing = wb.update_in(cx, |t, w, cx| t.input.read(cx).focus.is_focused(w));
    assert!(typing);
}

/// One click into the box of a window that is not selected: the words go there. They were taken for
/// keys of the canvas ("e": rename).
#[gpui::test]
fn a_click_into_another_windows_box_types_there(cx: &mut TestAppContext) {
    let (wb, cx) = open_said(cx);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            branch_3_made(&mut l.model);
            let mut reply = node(4, Some(3), Role::Assistant);
            reply.content.text = "ok".into();
            l.model.nodes[2].content.text = "in the branch".into();
            l.model.apply(Event::NodeCreated { node: reply });
            l.model.select(Some(2));
            l.model.mode = Mode::Normal;
        });
        w.focus(&t.focus);
    });
    draw(cx);
    let (main, _) = at(&wb, cx, 2);
    let (branch, _) = at(&wb, cx, 4);
    assert_ne!(main, branch);
    wb.update(cx, |t, _| {
        (t.glide, t.camera_auto) = (None, false);
        (t.camera.zoom, t.camera.pan) = (0.5, point(100., 100.));
    });
    draw(cx);
    for (win, typed) in [(branch, "question one"), (main, "e two")] {
        click_on(cx, sel(format!("box-{win}")));
        cx.simulate_input(typed);
        draw(cx);
        assert_eq!(boxed(&wb, cx), typed);
        let at = wb.read_with(cx, |t, _| (t.composer_win, t.renaming.is_some()));
        assert_eq!(at, (Some(win), false));
    }
}

/// So does a click on the free room of a box, selected or not, and on the line in it that says what
/// the next message costs; one on a control does that control's work and types nothing.
#[gpui::test]
fn a_click_on_a_boxs_free_room_types_there(cx: &mut TestAppContext) {
    let (wb, cx) = open_said(cx);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            branch_3_made(&mut l.model);
            let mut reply = node(4, Some(3), Role::Assistant);
            reply.content.text = "ok".into();
            l.model.nodes[2].content.text = "in the branch".into();
            l.model.apply(Event::NodeCreated { node: reply });
            l.model.select(Some(2));
            l.model.mode = Mode::Normal;
        });
        w.focus(&t.focus);
    });
    draw(cx);
    let (main, _) = at(&wb, cx, 2);
    let (branch, _) = at(&wb, cx, 4);
    wb.update(cx, |t, _| {
        (t.glide, t.camera_auto) = (None, false);
        (t.camera.zoom, t.camera.pan) = (0.5, point(100., 100.));
    });
    draw(cx);
    let typing = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        cx.update(|w, cx| wb.read(cx).input.read(cx).focus.is_focused(w))
    };
    // Under the text of the box that is not selected.
    let text = cx.debug_bounds(sel(format!("box-{branch}"))).unwrap();
    let under = point(text.center().x, text.bottom() + px(4.));
    cx.simulate_click(under, Modifiers::none());
    cx.simulate_input("e one");
    draw(cx);
    assert_eq!(boxed(&wb, cx), "e one");
    let now = wb.read_with(cx, |t, _| (t.composer_win, t.renaming.is_some()));
    assert_eq!(now, (Some(branch), false));
    // One of its controls: nothing is typed.
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(!typing(&wb, cx));
    click_on(cx, "composer-context");
    assert!(!typing(&wb, cx), "a control");
    cx.simulate_keystrokes("escape");
    draw(cx);
    // The selected one, over its text.
    let text = cx.debug_bounds(sel(format!("box-{main}"))).unwrap();
    cx.simulate_click(text.center(), Modifiers::none());
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(!typing(&wb, cx));
    let over = point(text.center().x, text.top() - px(4.));
    cx.simulate_click(over, Modifiers::none());
    assert!(typing(&wb, cx));
    assert_eq!(wb.read_with(cx, |t, _| t.composer_win), Some(main));
}

/// What was changed in a message waits in its editor while another workspace is open.
#[gpui::test]
fn an_open_editor_is_there_again_with_its_workspace(cx: &mut TestAppContext) {
    let (wb, cx) = open_said(cx);
    let (w, i) = hover(&wb, cx, 1);
    click_on(cx, sel(format!("edit-{w}-{i}")));
    cx.simulate_input(" again");
    let mut nodes = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.nodes.clone());
    open_workspace(&wb, cx, 2, &[]);
    assert!(!editing(&wb, cx));
    open_workspace(&wb, cx, 1, &nodes);
    let changed = "Make the timeout configurable again";
    assert_eq!(edit_text(&wb, cx).as_deref(), Some(changed));
    // Its message is gone by then: nothing to edit.
    open_workspace(&wb, cx, 2, &[]);
    nodes.clear();
    open_workspace(&wb, cx, 1, &nodes);
    assert!(!editing(&wb, cx));
}

/// The text a reply shows, changed while the connection broke: back in its editor, unless the
/// daemon has it.
#[gpui::test]
fn a_replys_text_that_was_lost_on_its_way_is_in_its_editor_again(cx: &mut TestAppContext) {
    let (wb, cx) = open_said(cx);
    for (arrived, text) in [(false, "shorter"), (true, "shortest")] {
        let (w, i) = at(&wb, cx, 2);
        wb.update_in(cx, |t, window, cx| {
            t.edit_reply(w, i, window, cx);
            let e = t.msg_edit.as_ref().unwrap().editor.clone();
            e.update(cx, |e, _| e.fill(text.into()));
            t.finish_msg_edit(clerse_theme::components::EditEnd::Save, window, cx);
        });
        let calls = sent(&wb, cx);
        assert!(matches!(calls[..], [Call::ReplyUpdate { .. }]), "{calls:?}");
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                l.model.on_lost(9, &calls[0]);
                l.model.on_closed("socket closed");
                l.model.on_connected();
            })
        });
        draw(cx);
        assert!(!editing(&wb, cx), "not known yet");
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                let mut nodes = l.model.nodes.clone();
                nodes[1].content.display_text = arrived.then(|| text.into());
                let list = Call::NodeList { project_id: 1 };
                l.model.on_response(&list, Ok(json!(nodes)));
            })
        });
        draw(cx);
        let there = edit_text(&wb, cx);
        assert_eq!(there.as_deref(), (!arrived).then_some(text));
        wb.update_in(cx, |t, w, cx| {
            t.finish_msg_edit(clerse_theme::components::EditEnd::Cancel, w, cx)
        });
        draw(cx);
        assert!(!editing(&wb, cx), "once");
        assert!(sent(&wb, cx).is_empty());
    }
}

/// R-A7 minor: the bubble editor owns the keys (pressed, not only typed: canvas keys like `b`
/// branch and `e` edit stay out), keeps open when it loses focus, and a Save of unchanged or
/// emptied text sends nothing.
#[gpui::test]
fn the_bubble_editor_keeps_its_keys_survives_a_blur_and_saves_only_a_change(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = open_said(cx);
    let (w, i) = hover(&wb, cx, 1);
    click_on(cx, sel(format!("edit-{w}-{i}")));
    cx.simulate_keystrokes("space b e");
    assert_eq!(
        edit_text(&wb, cx).as_deref(),
        Some("Make the timeout configurable be")
    );
    assert!(sent(&wb, cx).is_empty(), "no canvas key ran");
    // Another field (the composer) takes the focus; the bubble stays open (the artifact's).
    cx.update(|w, cx| {
        let input = wb.read(cx).input.clone();
        w.focus(&input.read(cx).focus);
    });
    // (gpui tells of the lost focus when the next frame draws.)
    draw(cx);
    let focused = cx.update(|w, cx| wb.read(cx).msg_edit_focused(w, cx));
    assert!(!focused, "the editor lost the focus");
    assert!(editing(&wb, cx));
    // Back to what was sent, then Save: nothing goes out.
    cx.update(|w, cx| {
        let e = wb.read(cx).msg_edit.as_ref().unwrap().editor.clone();
        w.focus(&e.read(cx).focus);
    });
    cx.simulate_keystrokes("backspace backspace backspace");
    click_on(cx, "edit-save");
    assert!(!editing(&wb, cx));
    assert!(sent(&wb, cx).is_empty());
    let status = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone())
    };
    assert_eq!(status(&wb, cx), "edit cancelled");
    // Emptied, then Save: nothing either.
    hover(&wb, cx, 1);
    click_on(cx, sel(format!("edit-{w}-{i}")));
    let backspaces = vec!["backspace"; 40].join(" ");
    cx.simulate_keystrokes(&backspaces);
    assert_eq!(edit_text(&wb, cx).as_deref(), Some(""));
    click_on(cx, "edit-save");
    assert!(sent(&wb, cx).is_empty());
    assert!(!editing(&wb, cx));
}

/// R-A7 minor: an undone retry in the selected window moves the selection to the shown chain's
/// tip, so the next prompt continues the attempt on screen.
#[gpui::test]
fn an_undone_retry_moves_the_selection_and_the_next_prompt_to_the_old_turn(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = open_said(cx);
    retried(&wb, cx, clerse_protocol::NodeStatus::Done);
    let selected = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.selected)
    };
    assert_eq!(selected(&wb, cx), Some(4));
    stands(&wb, cx, 3, 1);
    assert_eq!(selected(&wb, cx), Some(2));
    cx.simulate_keystrokes("enter");
    cx.simulate_input("go on");
    cx.simulate_keystrokes("enter");
    assert_eq!(
        sent(&wb, cx),
        vec![Call::TurnSend {
            node_id: 2,
            prompt: "go on".into(),
            options: Default::default(),
            attachments: vec![],
        }]
    );
}

/// R-A7: a message right after a `/clear` divider shares its node with the divider; Edit opens
/// the message's own editor, not one for the divider (which draws none and trapped the keys).
#[gpui::test]
fn edit_opens_on_the_first_message_after_a_clear(cx: &mut TestAppContext) {
    let (wb, cx) = open_said(cx);
    let mut user = node(3, Some(2), Role::User);
    user.content.text = "After the clear".into();
    user.content.session_epoch = 1;
    let mut reply = node(4, Some(3), Role::Assistant);
    reply.content.session_epoch = 1;
    incoming(
        &wb,
        cx,
        Incoming::msg(ServerMsg::event(Event::NodeCreated { node: user })),
    );
    incoming(
        &wb,
        cx,
        Incoming::msg(ServerMsg::event(Event::NodeCreated { node: reply })),
    );
    draw(cx);
    // M72: after `/clear`, only the new epoch's messages show; node 3 is item 0.
    incoming(
        &wb,
        cx,
        Incoming::msg(ServerMsg::event(Event::ChatCleared {
            node_id: 1,
            session_epoch: 1,
        })),
    );
    draw(cx);
    let i = wb.read_with(cx, |t, _| {
        let of_item = &t.live_ref().unwrap().node_of_item;
        assert_eq!(of_item.get(&(1, 0)), Some(&3));
        0
    });
    let b = cx
        .debug_bounds(sel(format!("msg-1-{i}")))
        .expect("the message is drawn");
    cx.simulate_mouse_move(b.center(), None, Modifiers::default());
    cx.run_until_parked();
    click_on(cx, sel(format!("edit-1-{i}")));
    draw(cx);
    assert!(
        cx.debug_bounds("edit-form").is_some(),
        "the bubble is an editor"
    );
    cx.simulate_input(" again");
    cx.simulate_keystrokes("enter");
    assert_eq!(
        sent(&wb, cx),
        vec![Call::TurnResend {
            node_id: 3,
            prompt: Some("After the clear again".into()),
            options: Default::default(),
        }]
    );
}

/// R-A7: a retry made elsewhere (another client, the socket) while reply 2 is selected: the
/// selection would stay in the attempt no longer shown, and the next prompt would go there. It
/// moves to the shown chain, so Enter continues the attempt on screen.
#[gpui::test]
fn a_selection_left_in_a_hidden_attempt_moves_to_the_shown_chain(cx: &mut TestAppContext) {
    cx.update(crate::app::bind_keys);
    let mut m = live_model();
    m.nodes[0].content.text = "Make the timeout configurable".into();
    m.select(Some(2));
    let mut user = node(3, None, Role::User);
    user.content.text = "Make the timeout configurable".into();
    user.content.resend_of = Some(1);
    for node in [user, node(4, Some(3), Role::Assistant)] {
        m.apply(Event::NodeCreated { node });
    }
    assert_eq!(m.selected, Some(2));
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.update(|w, _| w.activate_window());
    draw(cx);
    sent(&wb, cx);
    assert_eq!(
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.selected),
        Some(4)
    );
    cx.simulate_keystrokes("enter");
    cx.simulate_input("next");
    cx.simulate_keystrokes("enter");
    assert_eq!(
        sent(&wb, cx),
        vec![Call::TurnSend {
            node_id: 4,
            prompt: "next".into(),
            options: Default::default(),
            attachments: vec![],
        }]
    );
}

/// F1a (ADR 0013 / 0015): the mode read, the pill's pick and `/clear` name the chain on screen by
/// its tip (the retry's reply, 4), which the daemon resolves to the window; after an undo, the
/// first attempt's tip (2).
#[gpui::test]
fn mode_and_clear_name_the_shown_chains_tip(cx: &mut TestAppContext) {
    use clerse_protocol::PermissionMode as P;
    let (wb, cx) = open_said(cx);
    let window_calls = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        let mut calls = sent_all(wb, cx);
        calls.retain(|c| {
            matches!(
                c,
                Call::ChatGetMode { .. } | Call::ChatSetMode { .. } | Call::ChatClear { .. }
            )
        });
        calls
    };
    retried(&wb, cx, clerse_protocol::NodeStatus::Done);
    draw(cx);
    // The window is asked for by its new tip.
    assert_eq!(
        window_calls(&wb, cx),
        vec![Call::ChatGetMode { node_id: 4 }]
    );
    click_on(cx, "win-mode-frame-1");
    assert_eq!(
        window_calls(&wb, cx),
        vec![Call::ChatSetMode {
            node_id: 4,
            mode: P::Bypass,
            account_id: Some(1),
        }]
    );
    cx.simulate_keystrokes("enter");
    cx.simulate_input("/clear");
    cx.simulate_keystrokes("enter");
    assert_eq!(window_calls(&wb, cx), vec![Call::ChatClear { node_id: 4 }]);
    // Undone: the old tip.
    cx.simulate_keystrokes("escape");
    stands(&wb, cx, 3, 1);
    click_on(cx, "win-mode-frame-1");
    assert_eq!(
        window_calls(&wb, cx),
        vec![Call::ChatSetMode {
            node_id: 2,
            mode: P::Bypass,
            account_id: Some(1),
        }]
    );
}

/// C28 (ADR 0024): after an edit of a chat's first message, its title still comes from the
/// window's first attempt (where a rename is stored): on its window, in the crumb's switcher, and
/// in the crumb of a branch made inside the new attempt.
#[gpui::test]
fn an_edited_first_message_keeps_the_chats_title_in_the_switcher_and_crumb(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = open_said(cx);
    wb.update(cx, |t, _| {
        t.live_mut().unwrap().model.nodes[0].content.title = Some("Named".into());
    });
    retried(&wb, cx, clerse_protocol::NodeStatus::Done);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let made = Call::BranchCreate {
                project_id: 1,
                parent_id: Some(4),
                message_id: None,
                options: Default::default(),
            };
            l.model
                .on_response(&made, Ok(json!(heads_branch(node(5, Some(4), Role::User)))));
            l.model.select(Some(5));
            l.dirty = true;
        })
    });
    draw(cx);
    let (title, rows, crumb) = wb.read_with(cx, |t, _| {
        let title = t
            .scene
            .windows
            .iter()
            .find(|w| w.id == 1)
            .map(|w| w.title.clone());
        let rows: Vec<String> = crate::app::switcher::rows(&t.scene)
            .into_iter()
            .map(|r| r.title)
            .collect();
        let crumb: Vec<String> = t.scene.crumb.iter().map(|c| c.text.clone()).collect();
        (title, rows, crumb)
    });
    assert_eq!(title.as_deref(), Some("Named"));
    assert_eq!(rows, ["Named"]);
    assert_eq!(crumb.get(1).map(String::as_str), Some("Named"), "{crumb:?}");
}

/// A hidden reply is one line across the text column, in full screen too, and a click on it opens
/// the reply again.
#[gpui::test]
fn a_hidden_reply_leaves_a_line_to_click(cx: &mut TestAppContext) {
    let (wb, cx) = open_said(cx);
    for full in [false, true] {
        if full {
            wb.update_in(cx, |t, w, cx| t.toggle_expand(1, w, cx));
            cx.executor().advance_clock(clerse_theme::motion::dur(1000));
        }
        let (win, item) = at(&wb, cx, 2);
        let row: &'static str = Box::leak(format!("reply-{win}-{item}").into_boxed_str());
        let line: &'static str = Box::leak(format!("hidden-reply-{item}").into_boxed_str());
        let wide = cx.debug_bounds(row).unwrap().size.width;
        let mut reply = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.nodes[1].clone());
        for hidden in [true, false] {
            reply.content.hidden = hidden;
            let node = reply.clone();
            let updated = Event::NodeUpdated { node };
            incoming(&wb, cx, Incoming::msg(ServerMsg::event(updated)));
            draw(cx);
            if hidden {
                let b = cx.debug_bounds(line).expect("the line is drawn");
                let off = f32::from(b.size.width - wide).abs();
                assert!(
                    off < 1.,
                    "full screen {full}: {b:?}, the reply was {wide:?} wide"
                );
                sent(&wb, cx);
                click_on(cx, line);
                assert_eq!(
                    sent(&wb, cx),
                    vec![Call::ReplyUpdate {
                        node_id: 2,
                        hidden: Some(false),
                        display_text: None,
                    }]
                );
            }
        }
    }
}

/// The line of a hidden reply stands 6 px under the message above it and keeps the room of the
/// turn's time below, in a chat longer than its window too (UX page `.rfold`, `.tdur`).
#[gpui::test]
fn a_hidden_replys_line_has_the_pages_room(cx: &mut TestAppContext) {
    let (wb, cx) = open_said(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.nodes[0].content.text = "a line\n\n".repeat(80);
        let reply = &mut l.model.nodes[1];
        reply.status = clerse_protocol::NodeStatus::Done;
        reply.content.hidden = true;
        reply.content.finished_at = Some(reply.created_at + 5000);
        l.dirty = true;
    });
    draw(cx);
    let (win, item) = at(&wb, cx, 2);
    draw(cx);
    let mut drawn = |s: String| cx.debug_bounds(sel(s)).unwrap();
    let msg = drawn(format!("msg-{win}-{}", item - 1));
    let line = drawn(format!("hidden-reply-{item}"));
    let mark = drawn("tail-mark".into());
    let k = wb.read_with(cx, |t, _| t.camera.zoom);
    let above = f32::from(line.center().y - msg.bottom()) / k;
    let below = f32::from(mark.top() - line.center().y) / k;
    assert!((above - 7.).abs() < 1.5, "{above} px under the message");
    assert!((below - 45.).abs() < 1.5, "{below} px over the mark");
}

/// The messages run on under the box's branch tab, as far as the box: the mark at the end stands
/// 32 px over the tab (UX page: 26 + 30 px over the box, less the tab's 24).
#[gpui::test]
fn the_end_mark_stands_right_over_the_composer(cx: &mut TestAppContext) {
    let (wb, cx) = open_said(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.nodes[0].content.text = "a line\n\n".repeat(80);
        l.dirty = true;
    });
    draw(cx);
    draw(cx);
    let mark = cx.debug_bounds("tail-mark").unwrap();
    let boxed = cx.debug_bounds("composer-box").unwrap();
    let k = wb.read_with(cx, |t, _| t.camera.zoom);
    // Its row ends with the list.
    let gap = f32::from(boxed.top() - mark.bottom()) / k;
    assert!(gap.abs() < 1.5, "{gap}");
}
