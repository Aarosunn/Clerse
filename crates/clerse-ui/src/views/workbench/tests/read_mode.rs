use super::*;

#[gpui::test]
fn reader_round_trip_keeps_selection_draft_and_camera(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let input = wb.read_with(cx, |t, _| t.input.clone());
    let text = |cx: &mut VisualTestContext| input.read_with(cx, |i, _| i.content.to_string());
    cx.simulate_keystrokes("enter");
    cx.simulate_input("draft rc");
    assert_eq!(view_of(&wb, cx), View::Canvas, "r and c were text");
    cx.simulate_keystrokes("escape h");
    let before = wb.read_with(cx, |t, _| (t.camera, t.live_ref().unwrap().model.selected));
    cx.simulate_keystrokes("r");
    assert_eq!(view_of(&wb, cx), View::Reader);
    assert!(wb.read_with(cx, |t, _| t.reader.is_some()));
    // Canvas keys do not move the hidden canvas; the draft is in the Reader's composer.
    cx.simulate_keystrokes("h h -");
    assert_eq!(text(cx), "draft rc");
    let shown = wb.read_with(cx, |t, cx| {
        let r = t.reader.as_ref().unwrap().read(cx);
        (r.scene.thread.items.len(), r.cursor)
    });
    // Node 1's prompt is empty in this model, so only the reply shows; the cursor is on it.
    assert_eq!(shown, (1, Some(0)));
    cx.simulate_keystrokes("c");
    assert_eq!(view_of(&wb, cx), View::Canvas);
    let after = wb.read_with(cx, |t, _| (t.camera, t.live_ref().unwrap().model.selected));
    assert_eq!(before, after);
    assert_eq!(text(cx), "draft rc");
    // tab: the menu, and back.
    cx.simulate_keystrokes("tab");
    assert_eq!(view_of(&wb, cx), View::Menu);
    cx.simulate_keystrokes("tab");
    assert_eq!(view_of(&wb, cx), View::Canvas);
}

/// F verify4 25b/25d: with the Reader's composer focused, the header's canvas control (and the
/// rail's Canvas, the same action) still leaves read mode; the draft stays.
#[gpui::test]
fn a_click_leaves_read_mode_while_the_composer_has_the_keys(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_keystrokes("r");
    assert_eq!(view_of(&wb, cx), View::Reader);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("draft");
    let input = wb.read_with(cx, |t, _| t.input.clone());
    assert!(cx.update(|w, cx| input.read(cx).focus.is_focused(w)));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let b = cx.debug_bounds("reader-control-0").expect("the control");
    cx.simulate_click(b.center(), Modifiers::default());
    cx.run_until_parked();
    assert_eq!(view_of(&wb, cx), View::Canvas);
    assert_eq!(box_text(&wb, cx), "draft");
}

#[gpui::test]
fn expand_enters_read_mode_and_minimise_or_unexpand_leaves_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    for control in 0..3 {
        let win = wb.read_with(cx, |t, _| t.scene.selected.expect("a chat"));
        // The chat's maximise (or a double click on its tab) goes fullscreen = read mode.
        wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Focus(win), w, cx));
        cx.run_until_parked();
        assert_eq!(view_of(&wb, cx), View::Reader);
        // Minimise, Canvas and un-expand on the read chat each leave read mode.
        let b = cx
            .debug_bounds(Box::leak(
                format!("reader-control-{control}").into_boxed_str(),
            ))
            .expect("the control");
        cx.simulate_click(b.center(), Modifiers::default());
        cx.run_until_parked();
        assert_eq!(view_of(&wb, cx), View::Canvas, "control {control}");
    }
}

#[gpui::test]
fn a_branch_is_read_in_the_centre_and_esc_steps_back_then_leaves(cx: &mut TestAppContext) {
    cx.update(crate::views::bind_keys);
    let mut m = live_model();
    // 1 → 2 → 3 → 4 is the chat; 5 → 6 a branch off reply 2.
    let nodes = vec![
        node(1, None, Role::User),
        node(2, Some(1), Role::Assistant),
        node(3, Some(2), Role::User),
        node(4, Some(3), Role::Assistant),
        node(5, Some(2), Role::User),
        node(6, Some(5), Role::Assistant),
    ];
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    m.select(Some(4));
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("r");
    let reader = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, cx| {
            t.reader.as_ref().unwrap().read(cx).scene.clone()
        })
    };
    let s = reader(cx);
    let branch = s
        .right
        .groups
        .iter()
        .flat_map(|g| &g.items)
        .find_map(|i| match &i.body {
            crate::reader::SideBody::Window(w) if i.kind == crate::reader::SideKind::Branch => {
                Some(w.id)
            }
            _ => None,
        })
        .expect("the branch beside reply 2");
    assert!(s.thread.from.is_none());
    wb.update_in(cx, |t, w, cx| {
        t.reader_event(super::super::reader::ReaderEvent::ReadBranch(branch), w, cx)
    });
    cx.run_until_parked();
    let from = reader(cx).thread.from.expect("reading the branch");
    assert_eq!(from.node, 2);
    // a opens the collection panel; Esc closes it first, then goes back, then leaves.
    cx.simulate_keystrokes("a");
    assert!(reader(cx).pins_open);
    cx.simulate_keystrokes("escape");
    assert!(!reader(cx).pins_open);
    assert_eq!(view_of(&wb, cx), View::Reader);
    assert!(reader(cx).thread.from.is_some());
    cx.simulate_keystrokes("escape");
    assert_eq!(view_of(&wb, cx), View::Reader);
    assert!(reader(cx).thread.from.is_none(), "back in the chat");
    assert_eq!(
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.selected),
        Some(4),
        "back lands on the chat's tip, not on the reply the branch leaves from"
    );
    cx.simulate_keystrokes("escape");
    assert_eq!(view_of(&wb, cx), View::Canvas);
}

#[gpui::test]
fn esc_leaves_read_mode(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_keystrokes("r");
    assert_eq!(view_of(&wb, cx), View::Reader);
    cx.simulate_keystrokes("escape");
    assert_eq!(view_of(&wb, cx), View::Canvas);
}

#[gpui::test]
fn ctrl_l_in_the_live_reader_composer_changes_the_mode_that_is_sent(cx: &mut TestAppContext) {
    // Review-4 #2: the Reader had its own pill state, so the pill said "plan" and the turn
    // went out without `permission_mode`.
    let (wb, cx) = open_live(cx);
    sent(&wb, cx);
    cx.simulate_keystrokes("r enter");
    cx.simulate_input("plan it");
    cx.simulate_keystrokes("ctrl-l enter");
    let calls = sent(&wb, cx);
    let [Call::TurnSend { options, .. }] = &calls[..] else {
        panic!("{calls:?}")
    };
    assert_eq!(
        options.permission_mode,
        Some(clerse_protocol::PermissionMode::Plan)
    );
}

#[gpui::test]
fn the_reader_sends_and_answers_like_the_canvas(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    sent(&wb, cx);
    cx.simulate_keystrokes("r enter");
    cx.simulate_input("hello");
    cx.simulate_keystrokes("enter");
    assert_eq!(
        sent(&wb, cx),
        vec![Call::TurnSend {
            node_id: 2,
            prompt: "hello".into(),
            options: Default::default(),
            attachments: vec![],
        }]
    );
    incoming(&wb, cx, request("r1", 1));
    std::thread::sleep(std::time::Duration::from_millis(
        crate::state::MODAL_GRACE_MS + 50,
    ));
    let card = wb.read_with(cx, |t, cx| {
        let r = t.reader.as_ref().unwrap().read(cx);
        r.scene
            .thread
            .items
            .iter()
            .any(|i| matches!(i.item, Item::Permission(_)))
    });
    assert!(card, "the card is in the Reader's thread");
    cx.simulate_keystrokes("y");
    assert_eq!(
        responses(&sent(&wb, cx)),
        vec![("r1".to_string(), Decision::Allow)]
    );
}

#[gpui::test]
fn fifty_deltas_cost_one_reader_derive(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_keystrokes("r");
    let before = wb.read_with(cx, |t, _| t.live_ref().unwrap().derives);
    wb.update_in(cx, |t, w, cx| {
        for i in 0..50 {
            let msg = Incoming::msg(ServerMsg::event(Event::AssistantDelta {
                node_id: 2,
                text: format!("w{i} "),
            }));
            t.with_live(w, cx, |l| l.on_incoming(msg));
        }
    });
    cx.run_until_parked();
    wb.read_with(cx, |t, cx| {
        assert_eq!(t.live_ref().unwrap().derives, before + 1);
        let r = t.reader.as_ref().unwrap().read(cx);
        assert!(format!("{:?}", r.scene.thread.items[0]).contains("w49"));
    });
}

#[gpui::test]
fn a_dropped_esc_leaves_the_focus_in_the_composer(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_keystrokes("enter");
    // Freeze the guard's clock inside the grace period.
    wb.update(cx, |t, _| {
        t.live_mut().unwrap().started =
            std::time::Instant::now() + std::time::Duration::from_secs(3600)
    });
    incoming(&wb, cx, request("r1", 1));
    cx.simulate_keystrokes("escape");
    let input = wb.read_with(cx, |t, _| t.input.clone());
    assert!(cx.update(|w, cx| input.read(cx).focus.is_focused(w)));
}

#[gpui::test]
fn nothing_folds_while_a_window_is_expanded(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let parked = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| t.live_ref().unwrap().ui.parked.len())
    };
    cx.simulate_keystrokes("z p");
    assert_eq!(parked(&wb, cx), 0, "expanded: p does nothing");
    cx.simulate_keystrokes("z p");
    assert_eq!(parked(&wb, cx), 1, "back on the canvas: p folds");
}

#[gpui::test]
fn the_reader_falls_back_to_a_working_canvas(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_keystrokes("p r");
    cx.run_until_parked();
    wb.read_with(cx, |t, _| {
        assert_eq!(t.view(), View::Canvas, "parked: nothing to read");
        assert!(
            t.live_ref()
                .unwrap()
                .model
                .status
                .contains("nothing to read")
        );
    });
    let pan = wb.read_with(cx, |t, _| t.camera.pan);
    cx.simulate_keystrokes("h");
    assert_ne!(
        wb.read_with(cx, |t, _| t.camera.pan),
        pan,
        "canvas keys work"
    );
}

#[gpui::test]
fn a_fork_draft_typed_in_the_reader_stays_with_its_thread(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_keystrokes("r f");
    let mut draft = node(3, Some(2), Role::User);
    draft.status = NodeStatus::Draft;
    let call = Call::BranchCreate {
        project_id: 1,
        parent_id: Some(2),
    };
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let next = l.model.on_response(&call, Ok(json!(draft)));
            l.send_all(next);
        })
    });
    cx.run_until_parked();
    cx.simulate_input("fork draft");
    cx.simulate_keystrokes("escape k");
    let input = wb.read_with(cx, |t, _| t.input.clone());
    let text = |cx: &mut VisualTestContext| input.read_with(cx, |i, _| i.content.to_string());
    assert_eq!(text(cx), "", "thread 1 has no draft");
    cx.simulate_keystrokes("j");
    assert_eq!(text(cx), "fork draft");
}

#[gpui::test]
fn palette_view_commands_act_on_the_canvas(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let state = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| (t.live_ref().unwrap().ui.minimap, t.camera.zoom))
    };
    let (minimap, zoom) = state(&wb, cx);
    cx.simulate_keystrokes("tab ctrl-k m i n i m a p enter");
    assert_eq!(view_of(&wb, cx), View::Canvas);
    assert_eq!(state(&wb, cx).0, !minimap, "the minimap toggled");
    cx.simulate_keystrokes("tab ctrl-k z o o m space i n enter");
    assert!(state(&wb, cx).1 > zoom, "the camera zoomed in");
}
