use super::*;

#[gpui::test]
fn the_copy_button_under_a_message_of_yours_copies_its_text(cx: &mut TestAppContext) {
    const TEXT: &str = "Make the timeout **configurable**.\n\n- up to 120 s";
    cx.update(crate::views::bind_keys);
    let mut m = live_model();
    m.nodes[0].content.text = TEXT.into();
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.run_until_parked();
    let copied = |cx: &mut VisualTestContext| cx.read_from_clipboard().and_then(|c| c.text());
    // The user's message is node 1; the reply (node 2) has no copy button.
    let (win, item) = wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        *l.node_of_item.iter().find(|(_, n)| **n == 1).unwrap().0
    });
    assert!(
        cx.debug_bounds("copy-1-1").is_none(),
        "only your own messages"
    );
    click_on(cx, Box::leak(format!("copy-{win}-{item}").into_boxed_str()));
    assert_eq!(copied(cx).as_deref(), Some(TEXT), "the text as it was sent");
    // The Reader's bubble has the same button.
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("other".into()));
    cx.simulate_keystrokes("r");
    cx.run_until_parked();
    click_on(
        cx,
        Box::leak(format!("reader-copy-{item}").into_boxed_str()),
    );
    assert_eq!(copied(cx).as_deref(), Some(TEXT));
}

#[gpui::test]
fn edit_puts_the_message_back_in_the_box_and_enter_resends_it(cx: &mut TestAppContext) {
    cx.update(crate::views::bind_keys);
    let mut m = live_model();
    m.nodes[0].content.text = "Make the timeout configurable".into();
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.run_until_parked();
    let original = wb.read_with(cx, |t, _| {
        t.live_ref().unwrap().model.nodes[0].content.text.clone()
    });
    let (win, item) = wb.read_with(cx, |t, _| {
        *t.live_ref()
            .unwrap()
            .node_of_item
            .iter()
            .find(|(_, n)| **n == 1)
            .unwrap()
            .0
    });
    click_on(cx, Box::leak(format!("edit-{win}-{item}").into_boxed_str()));
    assert_eq!(box_text(&wb, cx), original);
    cx.simulate_keystrokes("enter");
    assert_eq!(
        sent(&wb, cx),
        vec![Call::TurnResend {
            node_id: 1,
            prompt: Some(original)
        }]
    );
    // The Reader's bubble has the same button.
    cx.simulate_keystrokes("r");
    cx.run_until_parked();
    click_on(
        cx,
        Box::leak(format!("reader-edit-{item}").into_boxed_str()),
    );
    assert!(wb.read_with(cx, |t, _| t.live_ref().unwrap().model.resend == Some(1)));
}

#[gpui::test]
fn a_failed_reply_has_a_retry_button_that_resends_its_prompt(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    turn_ends(
        &wb,
        cx,
        Event::Error {
            node_id: Some(2),
            message: "API Error: 529".into(),
            reason: Some(clerse_protocol::EndReason::Overloaded),
        },
    );
    sent(&wb, cx);
    click_on(cx, "retry");
    assert_eq!(
        sent(&wb, cx),
        vec![Call::TurnResend {
            node_id: 1,
            prompt: None
        }]
    );
}

/// Reads and searches fold into one line that a click opens; a single line's click opens
/// that tool's attachment window, as `o` does.
#[gpui::test]
fn a_tool_summary_line_unfolds_and_a_single_line_opens_its_window(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let ev = |e| Incoming::msg(ServerMsg::event(e));
    for (id, name, input) in [
        ("t0", "Read", json!({"file_path": "a.rs"})),
        ("t1", "Grep", json!({"pattern": "x"})),
        (
            "t2",
            "Edit",
            json!({"file_path": "b.rs", "old_string": "a", "new_string": "b"}),
        ),
    ] {
        incoming(
            &wb,
            cx,
            ev(Event::ToolUse {
                node_id: 2,
                id: id.into(),
                name: name.into(),
                input,
                started_at: None,
            }),
        );
        incoming(
            &wb,
            cx,
            ev(Event::ToolResult {
                node_id: 2,
                tool_use_id: id.into(),
                content: "ok".into(),
                is_error: false,
                finished_at: None,
            }),
        );
    }
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    // Items of node 2: the reply, then the summary line, then the edit.
    let (win, reply) = wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        let at = l
            .node_of_item
            .iter()
            .filter(|(_, n)| **n == 2)
            .map(|(k, _)| *k);
        at.min_by_key(|k| k.1).unwrap()
    });
    let group: &'static str = Box::leak(format!("tools-{win}-{}", reply + 1).into_boxed_str());
    let edit: &'static str = Box::leak(format!("tool-{win}-{}-2", reply + 2).into_boxed_str());
    click_on(cx, group);
    wb.read_with(cx, |t, _| {
        assert!(t.live_ref().unwrap().ui.tools_open.contains(&(2, 0)));
    });
    let row: &'static str = Box::leak(format!("tool-{win}-{}-0", reply + 1).into_boxed_str());
    // Its rows are drawn now, and a read row opens its file window.
    sent(&wb, cx);
    click_on(cx, row);
    let calls = sent(&wb, cx);
    assert!(
        matches!(&calls[..], [Call::ViewCreate { tabs, .. }] if tabs[0].tool_use_id.as_deref() == Some("t0")),
        "{calls:?}"
    );
    click_on(cx, group);
    wb.read_with(cx, |t, _| {
        assert!(t.live_ref().unwrap().ui.tools_open.is_empty())
    });
    click_on(cx, edit);
    let calls = sent(&wb, cx);
    assert!(
        matches!(&calls[..], [Call::ViewCreate { tabs, .. }] if tabs[0].tool_use_id.as_deref() == Some("t2")),
        "{calls:?}"
    );

    // The dash on a finished line folds every finished tool line of every chat into one
    // chip after the reply; the chip's click brings them all back.
    let min: &'static str = Box::leak(format!("tool-min-{win}-{}-2", reply + 2).into_boxed_str());
    let chip: &'static str =
        Box::leak(format!("tools-folded-{win}-{}", reply + 1).into_boxed_str());
    assert!(cx.debug_bounds(chip).is_none());
    click_on(cx, min);
    wb.read_with(cx, |t, _| assert!(t.live_ref().unwrap().ui.tools_min));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    // (debug bounds of lines that left are not cleared: the chip being drawn is the proof.)
    assert!(cx.debug_bounds(chip).is_some());
    // The dash stopped at mouse down: the line's own click (open its View) did not also
    // fire, and no tool line is left in the scene.
    assert!(sent(&wb, cx).is_empty());
    wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == win).unwrap();
        let Body::Thread { items, .. } = &w.body else {
            panic!()
        };
        assert!(
            !items
                .iter()
                .any(|i| matches!(i, Item::Tool(_) | Item::ToolGroup(_))),
            "{items:?}"
        );
        assert!(items.iter().any(|i| matches!(i, Item::ToolsFolded(_))));
    });
    let chip: &'static str =
        Box::leak(format!("tools-folded-{win}-{}", reply + 1).into_boxed_str());
    click_on(cx, chip);
    wb.read_with(cx, |t, _| assert!(!t.live_ref().unwrap().ui.tools_min));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
}

#[gpui::test]
fn the_plan_card_dismisses_to_a_note_and_the_note_reopens_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    incoming(
        &wb,
        cx,
        Incoming::msg(ServerMsg::event(Event::ToolUse {
            node_id: 2,
            id: "p".into(),
            name: "TaskCreate".into(),
            input: json!({"subject": "b"}),
            started_at: None,
        })),
    );
    let task = |id: &str, status| clerse_protocol::PlanTask {
        id: id.into(),
        subject: id.into(),
        description: String::new(),
        active_form: None,
        status,
    };
    incoming(
        &wb,
        cx,
        Incoming::msg(ServerMsg::event(Event::PlanUpdated {
            node_id: 2,
            tasks: vec![
                task("a", clerse_protocol::TaskStatus::Completed),
                task("b", clerse_protocol::TaskStatus::Pending),
            ],
        })),
    );
    let has = |wb: &Entity<Workbench>, cx: &mut VisualTestContext, plan: bool| {
        wb.read_with(cx, |t, _| {
            t.scene.windows.iter().any(|w| match &w.body {
                Body::Thread { items, .. } => items.iter().any(|i| match i {
                    Item::Plan(_) => plan,
                    Item::PlanNote { done: 1, total: 2 } => !plan,
                    _ => false,
                }),
                _ => false,
            })
        })
    };
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert!(has(&wb, cx, true));
    click_on(cx, "plan-dismiss");
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert!(has(&wb, cx, false), "the card became the note");
    // A long reply above, read from the top: the card would come back below the fold.
    wb.update(cx, |t, cx| {
        let l = t.live_mut().unwrap();
        let n = l.model.nodes.iter_mut().find(|n| n.id == 2).unwrap();
        n.content.text = "a line\n\n".repeat(80);
        l.dirty = true;
        t.windows[&1].update(cx, |w, _| {
            w.follow_tail = false;
            w.scroll.set_offset(point(px(0.), px(0.)));
        });
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    // The note's own click (it is below the fold here, so not through the pointer).
    let note = wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == 1).unwrap();
        let Body::Thread { items, .. } = &w.body else {
            panic!()
        };
        (items.iter())
            .position(|i| matches!(i, Item::PlanNote { .. }))
            .unwrap()
    });
    wb.update(cx, |t, cx| {
        t.tool_click(1, note, crate::views::items::ToolClick::Plan, cx)
    });
    cx.run_until_parked();
    assert!(has(&wb, cx, true), "the note brought the card back");
    // ...scrolled into view (F verify4 05), not left under the composer.
    let item = wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == 1).unwrap();
        let Body::Thread { items, .. } = &w.body else {
            panic!()
        };
        items
            .iter()
            .position(|i| matches!(i, Item::Plan(_)))
            .unwrap()
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let (top, bottom, view) = wb.read_with(cx, |t, cx| {
        let s = t.windows[&1].read(cx).scroll.clone();
        // Child bounds are unscrolled: add the offset for where the card shows.
        let (b, off) = (s.bounds_for_item(item).unwrap(), s.offset().y);
        (b.origin.y + off, b.bottom() + off, s.bounds())
    });
    assert!(
        top >= view.origin.y && bottom <= view.bottom(),
        "{top:?}..{bottom:?} in {view:?}"
    );
}
