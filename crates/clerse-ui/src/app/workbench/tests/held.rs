use super::*;

/// A live workbench with window 1's reply (node 2) streaming and the composer open.
fn busy_live(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.simulate_keystrokes("enter");
    incoming(
        &wb,
        cx,
        Incoming::msg(ServerMsg::event(Event::AssistantDelta {
            node_id: 2,
            text: "wor".into(),
        })),
    );
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    sent(&wb, cx);
    (wb, cx)
}

fn done() -> Event {
    Event::Result {
        node_id: 2,
        text: "ok".into(),
        cost_usd: None,
        session_id: None,
        usage: json!(null),
        is_error: false,
        reason: None,
    }
}

fn held(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<String> {
    wb.read_with(cx, |t, _| t.queue.paragraphs(1).to_vec())
}

#[gpui::test]
fn enter_during_a_turn_holds_and_more_sends_append(cx: &mut TestAppContext) {
    let (wb, cx) = busy_live(cx);
    cx.simulate_input("one");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("two");
    cx.simulate_keystrokes("enter");
    assert_eq!(sent(&wb, cx), vec![], "nothing sent while the turn runs");
    assert_eq!(held(&wb, cx), ["one", "two"]);
    assert_eq!(box_text(&wb, cx), "");
}

#[gpui::test]
fn a_description_and_a_side_question_are_not_held_while_the_turn_runs(cx: &mut TestAppContext) {
    // Both used to land in the held tray and go out later as a paid turn.
    let (wb, cx) = busy_live(cx);
    wb.update(cx, |t, _| t.live_mut().unwrap().model.arm_description());
    cx.simulate_input("what this chat is");
    cx.simulate_keystrokes("enter");
    let calls = sent(&wb, cx);
    assert!(
        matches!(&calls[..], [Call::ChatUpdate { description: Some(d), .. }] if d == "what this chat is"),
        "{calls:?}"
    );
    assert!(held(&wb, cx).is_empty());
    // The composer is open again for a side question while the reply still streams.
    cx.simulate_keystrokes("enter");
    wb.update(cx, |t, _| t.live_mut().unwrap().model.arm_btw());
    cx.simulate_input("why?");
    cx.simulate_keystrokes("enter");
    let calls = sent(&wb, cx);
    assert!(
        matches!(&calls[..], [Call::AsideAsk { prompt, .. }] if prompt == "why?"),
        "{calls:?}"
    );
    assert!(held(&wb, cx).is_empty());
}

#[gpui::test]
fn the_held_text_is_sent_to_the_tail_when_the_turn_is_done(cx: &mut TestAppContext) {
    let (wb, cx) = busy_live(cx);
    cx.simulate_input("one");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("two");
    cx.simulate_keystrokes("enter");
    turn_ends(&wb, cx, done());
    assert_eq!(
        sent(&wb, cx),
        vec![Call::TurnSend {
            node_id: 2,
            prompt: "one\n\ntwo".into(),
            options: Default::default(),
            attachments: vec![],
        }]
    );
    assert!(held(&wb, cx).is_empty());
}

/// review-p4: a held message of a chat closed meanwhile is never sent into it (a paid turn
/// nobody sees); it goes back to that chat's text box.
/// Both windows fully in view at the camera's target (where a glide ends).
fn both_in_view(wb: &Entity<Workbench>, cx: &mut VisualTestContext, a: WinId, b: WinId) {
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let (w, h) = cx.update(|w, _| size_f(w.viewport_size()));
    let c = chrome::canvas_rect(w, h);
    wb.read_with(cx, |t, _| {
        let cam = t.target_camera();
        for id in [a, b] {
            let r = t
                .scene
                .windows
                .iter()
                .find(|w| w.id == id)
                .expect("drawn")
                .rect;
            let pan = (cam.pan.x, cam.pan.y);
            let d = reveal(r, pan, cam.zoom, c, t.scene.minimap);
            assert_eq!(d, (0., 0.), "window {id} at {r:?}, pan {pan:?}");
        }
    });
}

/// The camera far away from everything (a manual pan).
fn pan_away(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera.pan = point(0., -4000.);
    });
}

/// review-p4 rec. 3: `b` shows the new branch with the window it forks from when both fit.
#[gpui::test]
fn a_new_branch_is_shown_with_the_window_it_forks_from(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    // Tall and wide enough for the chat and the branch under it, shifted right (both 860 wide).
    cx.simulate_resize(gpui::size(px(2400.), px(2400.)));
    pan_away(&wb, cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let made = Call::BranchCreate {
            project_id: 1,
            parent_id: Some(2),
            message_id: None,
            options: Default::default(),
        };
        l.model
            .on_response(&made, Ok(json!(heads_branch(node(3, Some(2), Role::User)))));
        l.dirty = true;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let branch = wb.read_with(cx, |t, _| t.scene.selected.unwrap());
    assert_ne!(branch, 1, "the branch has its own window");
    both_in_view(&wb, cx, 1, branch);
}

/// review-p4 rec. 2, C25: a View the user asked for tiles in its chat's section and the camera
/// fits the section (UX page `refit`), so it shows with the chat.
#[gpui::test]
fn a_new_view_is_shown_with_its_chats_section(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    pan_away(&wb, cx);
    let item = clerse_protocol::ViewItem {
        kind: clerse_protocol::ViewKind::Note,
        title: "n".into(),
        node_id: None,
        tool_use_id: None,
        path: None,
        text: Some("x".into()),
        media_type: None,
        data: None,
    };
    let view = clerse_protocol::View {
        id: 5,
        project_id: 1,
        node_id: Some(2),
        linked_id: None,
        state: clerse_protocol::ViewState::Open,
        item: item.clone(),
        place: None,
        call: None,
        created_at: 0,
        updated_at: 0,
    };
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.send_all(vec![Call::ViewCreate {
            project_id: 1,
            node_id: Some(2),
            linked_id: None,
            state: clerse_protocol::ViewState::Open,
            item,
        }]);
        l.model.apply(Event::ViewUpdated { view });
        l.dirty = true;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let v = crate::viewer::view_win(5);
    let section = |id| {
        wb.read_with(cx, |t, _| {
            (t.scene.windows.iter().find(|w| w.id == id)).and_then(|w| w.section)
        })
    };
    assert_eq!(
        section(v),
        section(1),
        "the View tiles in the chat's section"
    );
    fits_section(&wb, cx, 1);
}

#[gpui::test]
fn a_closed_chat_does_not_send_its_held_text(cx: &mut TestAppContext) {
    let (wb, cx) = busy_live(cx);
    cx.simulate_input("held");
    cx.simulate_keystrokes("enter");
    wb.update(cx, |t, _| {
        let mut root = node(1, None, Role::User);
        root.content.off_canvas = true;
        let close = Call::ChatCanvas {
            node_id: 1,
            off_canvas: true,
        };
        t.live_mut()
            .unwrap()
            .model
            .on_response(&close, Ok(json!(root)));
    });
    turn_ends(&wb, cx, done());
    assert_eq!(sent(&wb, cx), vec![]);
    assert!(held(&wb, cx).is_empty());
    let kept = wb.read_with(cx, |t, _| t.drafts.get(&1).cloned());
    assert!(
        kept.as_deref() == Some("held") || box_text(&wb, cx) == "held",
        "{kept:?}"
    );
}

#[gpui::test]
fn up_takes_the_held_text_back_into_the_box(cx: &mut TestAppContext) {
    let (wb, cx) = busy_live(cx);
    cx.simulate_input("one");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("two");
    cx.simulate_keystrokes("enter");
    cx.simulate_keystrokes("up");
    assert_eq!(box_text(&wb, cx), "two");
    assert_eq!(held(&wb, cx), vec!["one"]);
    wb.update(cx, |t, cx| {
        t.input.update(cx, |i, cx| {
            i.fill(String::new());
            cx.notify();
        });
    });
    cx.simulate_keystrokes("up");
    assert_eq!(box_text(&wb, cx), "one");
    assert!(held(&wb, cx).is_empty());
    turn_ends(&wb, cx, done());
    assert_eq!(sent(&wb, cx), vec![], "edited text is not sent by itself");
}

#[gpui::test]
fn a_failed_turn_returns_the_held_text_and_keeps_what_is_typed(cx: &mut TestAppContext) {
    let (wb, cx) = busy_live(cx);
    cx.simulate_input("held");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("typed");
    turn_ends(
        &wb,
        cx,
        Event::Error {
            node_id: Some(2),
            message: "boom".into(),
            reason: None,
        },
    );
    assert_eq!(sent(&wb, cx), vec![]);
    assert_eq!(box_text(&wb, cx), "held\n\ntyped");
    assert!(held(&wb, cx).is_empty());
}

#[gpui::test]
fn a_stopped_turn_returns_the_held_text_unsent(cx: &mut TestAppContext) {
    let (wb, cx) = busy_live(cx);
    cx.simulate_input("held");
    cx.simulate_keystrokes("enter");
    // The daemon's cancel ends the turn as an error with the typed reason `cancelled`.
    turn_ends(
        &wb,
        cx,
        Event::Error {
            node_id: Some(2),
            message: "cancelled".into(),
            reason: Some(clerse_protocol::EndReason::Cancelled),
        },
    );
    assert_eq!(sent(&wb, cx), vec![]);
    assert_eq!(box_text(&wb, cx), "held");
}

/// M69: the stop takes a moment. What was held before it is back in the box at once; what is sent
/// after it goes out when the turn is over, though that is no normal end.
#[gpui::test]
fn a_message_sent_right_after_a_stop_goes_out_when_the_turn_is_over(cx: &mut TestAppContext) {
    let (wb, cx) = busy_live(cx);
    cx.simulate_input("before");
    cx.simulate_keystrokes("enter ctrl-c");
    assert_eq!(box_text(&wb, cx), "before");
    assert!(held(&wb, cx).is_empty());
    cx.simulate_keystrokes("ctrl-a backspace");
    cx.simulate_input("after");
    sent(&wb, cx);
    cx.simulate_keystrokes("enter");
    assert_eq!(sent(&wb, cx), vec![], "the turn still runs");
    let over = Event::Error {
        node_id: Some(2),
        message: "cancelled".into(),
        reason: Some(clerse_protocol::EndReason::Cancelled),
    };
    turn_ends(&wb, cx, over);
    let calls = sent(&wb, cx);
    assert!(
        matches!(&calls[..], [Call::TurnSend { node_id: 2, prompt, .. }] if prompt == "after"),
        "{calls:?}"
    );
    assert_eq!(box_text(&wb, cx), "");
}

#[gpui::test]
fn the_tray_shows_held_lines_and_its_buttons_edit_and_clear(cx: &mut TestAppContext) {
    let (wb, cx) = busy_live(cx);
    assert!(cx.debug_bounds("queue-edit").is_none());
    cx.simulate_input("one");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("two");
    cx.simulate_keystrokes("enter");
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    click_on(cx, "queue-edit");
    assert_eq!(box_text(&wb, cx), "one\n\ntwo");
    assert!(held(&wb, cx).is_empty());
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert!(
        wb.read_with(cx, |t, cx| t.windows[&1].read(cx).queue.is_empty()),
        "tray is gone"
    );
    cx.simulate_input("x");
    cx.simulate_keystrokes("enter");
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    click_on(cx, "queue-clear");
    assert!(held(&wb, cx).is_empty());
    turn_ends(&wb, cx, done());
    assert_eq!(sent(&wb, cx), vec![], "a cleared message is never sent");
}

/// M69: ctrl-c in the composer stops the running turn only when nothing is selected there; with a
/// selection it copies.
#[gpui::test]
fn ctrl_c_stops_a_running_turn_unless_text_is_selected(cx: &mut TestAppContext) {
    let (wb, cx) = busy_live(cx);
    cx.simulate_input("draft");
    cx.simulate_keystrokes("ctrl-a ctrl-c");
    let cancels = |calls: Vec<Call>| {
        calls
            .iter()
            .filter(|c| matches!(c, Call::TurnCancel { .. }))
            .count()
    };
    assert_eq!(
        cancels(sent(&wb, cx)),
        0,
        "a selection is copied, not a stop"
    );
    cx.simulate_keystrokes("right ctrl-c");
    assert_eq!(
        cancels(sent(&wb, cx)),
        1,
        "nothing selected: ctrl-c stops the turn"
    );
}

/// M69: a turn that waits on a request card stops like any other: by ctrl-c on the canvas, by
/// ctrl-c in the text box and by the stop square, also right after the card appeared.
#[gpui::test]
fn a_turn_waiting_on_a_card_stops_by_key_and_by_square(cx: &mut TestAppContext) {
    let (wb, cx) = busy_live(cx);
    incoming(&wb, cx, request("r1", 1));
    let stop = vec![Call::TurnCancel { node_id: Some(2) }];
    sent(&wb, cx);
    cx.simulate_keystrokes("ctrl-c");
    assert_eq!(sent(&wb, cx), stop, "ctrl-c in the text box");
    cx.simulate_keystrokes("escape ctrl-c");
    assert_eq!(sent(&wb, cx), stop, "ctrl-c on the canvas");
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    wb.update_in(cx, |t, w, cx| {
        t.composer_hit(clerse_theme::components::ComposerHit::Stop, w, cx)
    });
    assert_eq!(sent(&wb, cx), stop, "the stop square");
}

/// M70: with a card waiting and the canvas holding the keys, Enter opens the text box: what
/// follows is a queued message, never an answer to the card, and it goes out at the turn's end.
#[gpui::test]
fn enter_over_a_waiting_card_queues_the_text_and_answers_nothing(cx: &mut TestAppContext) {
    let (wb, cx) = busy_live(cx);
    cx.simulate_keystrokes("escape");
    incoming(&wb, cx, request("r1", 1));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(
            crate::state::MODAL_GRACE_MS + 50,
        ));
    cx.simulate_keystrokes("enter");
    cx.simulate_input("and");
    cx.simulate_keystrokes("enter");
    assert_eq!(sent(&wb, cx), vec![], "a, n and d are text, not decisions");
    assert_eq!(held(&wb, cx), ["and"]);
    // Esc gives the keys back to the card.
    cx.simulate_keystrokes("escape y");
    assert!(
        matches!(&sent(&wb, cx)[..], [Call::PermissionRespond { decision, .. }]
            if *decision == clerse_protocol::Decision::Allow)
    );
    turn_ends(&wb, cx, done());
    assert!(
        matches!(&sent(&wb, cx)[..], [Call::TurnSend { node_id: 2, prompt, .. }] if prompt == "and")
    );
}

/// A click into the text box gives it the keys for good: an event of the running turn right after
/// it leaves them there, so the message typed is held, not read as canvas commands. A click on
/// bare canvas gives them back the same way.
#[gpui::test]
fn a_click_keeps_the_keys_where_it_put_them_when_an_event_arrives(cx: &mut TestAppContext) {
    let (wb, cx) = busy_live(cx);
    cx.simulate_keystrokes("escape");
    let delta = || {
        Incoming::msg(ServerMsg::event(Event::AssistantDelta {
            node_id: 2,
            text: "more".into(),
        }))
    };
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let at = wb.read_with(cx, |t, cx| t.input.read(cx).bounds.center());
    cx.simulate_click(at, Modifiers::default());
    incoming(&wb, cx, delta());
    cx.simulate_input("msg");
    cx.simulate_keystrokes("enter");
    assert_eq!(held(&wb, cx), ["msg"]);
    let bare = point(px(90.), px(500.));
    cx.simulate_click(bare, Modifiers::default());
    incoming(&wb, cx, delta());
    cx.simulate_input("z");
    assert_eq!(box_text(&wb, cx), "", "the canvas has the keys");
}

/// REV2 D4: opening another workspace says nothing about the reply a message is held for.
#[gpui::test]
fn a_held_message_waits_while_another_workspace_is_open(cx: &mut TestAppContext) {
    let (wb, cx) = busy_live(cx);
    cx.simulate_input("then run the tests");
    cx.simulate_keystrokes("enter");
    let open = |cx: &mut VisualTestContext, project_id, nodes: Vec<clerse_protocol::Node>| {
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| drop(l.model.open_project(project_id)));
            // The list is still on its way.
            t.with_live(w, cx, |_| {});
            t.with_live(w, cx, |l| {
                let list = Call::NodeList { project_id };
                let next = l.model.on_response(&list, Ok(json!(nodes)));
                l.send_all(next);
            });
        });
        draw(cx);
    };
    let mut other = node(20, None, Role::User);
    other.project_id = 2;
    open(cx, 2, vec![other]);
    assert_eq!(held(&wb, cx), ["then run the tests"]);
    sent(&wb, cx);
    // Its reply ended meanwhile.
    let there = vec![node(1, None, Role::User), node(2, Some(1), Role::Assistant)];
    open(cx, 1, there);
    let calls = sent(&wb, cx);
    let turns: Vec<_> = (calls.iter())
        .filter(|c| matches!(c, Call::TurnSend { .. }))
        .collect();
    assert!(
        matches!(&turns[..], [Call::TurnSend { node_id: 2, prompt, .. }] if prompt == "then run the tests"),
        "{calls:?}"
    );
    assert!(held(&wb, cx).is_empty());
}
