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
            offset: None,
        })),
    );
    draw(cx);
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
    wb.read_with(cx, |t, _| t.queue.paragraphs(1))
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

/// A held message of a chat closed meanwhile is never sent into it (a paid turn
/// nobody sees); it goes back to that chat's text box.
/// Both windows fully in view at the camera's target (where a glide ends).
fn both_in_view(wb: &Entity<Workbench>, cx: &mut VisualTestContext, a: WinId, b: WinId) {
    draw(cx);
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
    draw(cx);
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera.pan = point(0., -4000.);
    });
}

/// `b` shows the new branch with the window it forks from when both fit.
#[gpui::test]
fn a_new_branch_is_shown_with_the_window_it_forks_from(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    // Tall and wide enough for the chat and the branch under it, shifted right (both 860 wide).
    cx.simulate_resize(gpui::size(px(2400.), px(2400.)));
    pan_away(&wb, cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        branch_3_made(&mut l.model);
        l.dirty = true;
    });
    draw(cx);
    let branch = wb.read_with(cx, |t, _| t.scene.selected.unwrap());
    assert_ne!(branch, 1, "the branch has its own window");
    both_in_view(&wb, cx, 1, branch);
}

/// C25: a View the user asked for tiles in its chat's section and the camera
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
    draw(cx);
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
    let kept = wb.read_with(cx, |t, _| t.drafts.get(&1).map(|d| d.text.clone()));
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
    draw(cx);
    click_on(cx, "queue-edit");
    assert_eq!(box_text(&wb, cx), "one\n\ntwo");
    assert!(held(&wb, cx).is_empty());
    draw(cx);
    assert!(
        wb.read_with(cx, |t, cx| t.windows[&1].read(cx).queue.is_empty()),
        "tray is gone"
    );
    cx.simulate_input("x");
    cx.simulate_keystrokes("enter");
    draw(cx);
    click_on(cx, "queue-clear");
    assert!(held(&wb, cx).is_empty());
    turn_ends(&wb, cx, done());
    assert_eq!(sent(&wb, cx), vec![], "a cleared message is never sent");
}

fn status(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
    draw(cx);
    wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone())
}

/// Two messages wait, the second with a file, and "half" stands in the box. Then the x.
fn cleared(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    file: &clerse_protocol::AttachmentInput,
) {
    cx.simulate_input("one");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("two");
    wb.update(cx, |t, _| t.live_mut().unwrap().model.attach(file.clone()));
    cx.simulate_keystrokes("enter");
    cx.simulate_input("half");
    draw(cx);
    click_on(cx, "queue-clear");
    assert!(held(wb, cx).is_empty());
}

fn a_file() -> clerse_protocol::AttachmentInput {
    clerse_protocol::AttachmentInput {
        kind: clerse_protocol::AttachmentKind::File,
        name: "a.txt".into(),
        media_type: None,
        data: "one".into(),
    }
}

/// F52: the x of the queue is one click beside "edit". Undo brings all of it back, by ctrl-z in the
/// box and by `u` on the canvas: in order, in front of what was queued since, with its files, and it
/// goes out on what was picked.
#[gpui::test]
fn undo_brings_a_cleared_queue_back(cx: &mut TestAppContext) {
    for on_canvas in [false, true] {
        let (wb, cx) = busy_live(cx);
        let picked = clerse_protocol::TurnOptions {
            account_id: Some(2),
            model: Some("opus".into()),
            effort: None,
        };
        wb.update(cx, |t, _| t.controls.pick_again(1, picked.clone()));
        cleared(&wb, cx, &a_file());
        let said = "2 queued messages removed, ctrl-z brings them back";
        assert_eq!(status(&wb, cx), said);
        if on_canvas {
            cx.simulate_keystrokes("ctrl-a backspace");
            cx.simulate_input("three");
            cx.simulate_keystrokes("enter escape u");
            assert_eq!(held(&wb, cx), ["one", "two", "three"]);
        } else {
            cx.simulate_keystrokes("ctrl-z");
            assert_eq!(held(&wb, cx), ["one", "two"]);
            assert_eq!(box_text(&wb, cx), "half");
        }
        sent(&wb, cx);
        turn_ends(&wb, cx, done());
        let calls = sent(&wb, cx);
        let turn = calls.iter().find_map(|c| match c {
            Call::TurnSend {
                prompt,
                options,
                attachments,
                ..
            } => Some((prompt.as_str(), options, &attachments[..])),
            _ => None,
        });
        let all = match on_canvas {
            true => "one\n\ntwo\n\nthree",
            false => "one\n\ntwo",
        };
        assert_eq!(turn, Some((all, &picked, &[a_file()][..])));
    }
}

/// The line names the key that does it where the keys are.
#[gpui::test]
fn a_queue_cleared_from_the_canvas_names_u(cx: &mut TestAppContext) {
    let (wb, cx) = busy_live(cx);
    cx.simulate_input("one");
    cx.simulate_keystrokes("enter escape");
    click_on(cx, "queue-clear");
    let said = "1 queued message removed, u brings it back";
    assert_eq!(status(&wb, cx), said);
    cx.simulate_keystrokes("u");
    assert_eq!(held(&wb, cx), ["one"]);
}

/// The reply ended, or was stopped, before the undo: nothing goes out by itself, the messages are in
/// the text box.
#[gpui::test]
fn a_cleared_queue_whose_reply_is_over_comes_back_to_the_box(cx: &mut TestAppContext) {
    for stopped in [false, true] {
        let (wb, cx) = busy_live(cx);
        cleared(&wb, cx, &a_file());
        match stopped {
            true => cx.simulate_keystrokes("ctrl-c"),
            false => turn_ends(&wb, cx, done()),
        }
        sent(&wb, cx);
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(box_text(&wb, cx), "one\n\ntwo\n\nhalf");
        assert!(status(&wb, cx).contains("in the text box"));
        let files = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.attachments.len());
        assert_eq!(files, 1);
        assert!(held(&wb, cx).is_empty());
        assert_eq!(sent(&wb, cx), vec![]);
    }
}

/// Redo takes out what undo brought back, and nothing that was queued since. In the box ctrl-z is the
/// text's own as soon as that changed.
#[gpui::test]
fn redo_clears_the_same_messages_again(cx: &mut TestAppContext) {
    let (wb, cx) = busy_live(cx);
    cleared(&wb, cx, &a_file());
    cx.simulate_input("!");
    cx.simulate_keystrokes("ctrl-z");
    assert!(held(&wb, cx).is_empty());
    cx.simulate_keystrokes("escape u");
    assert_eq!(held(&wb, cx), ["one", "two"]);
    cx.simulate_keystrokes("enter ctrl-a backspace");
    cx.simulate_input("three");
    cx.simulate_keystrokes("enter escape ctrl-r");
    assert_eq!(held(&wb, cx), ["three"]);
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
    draw(cx);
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
            offset: None,
        }))
    };
    draw(cx);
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
    let mut other = node(20, None, Role::User);
    other.project_id = 2;
    open_workspace(&wb, cx, 2, &[other]);
    assert_eq!(held(&wb, cx), ["then run the tests"]);
    sent(&wb, cx);
    // Its reply ended meanwhile.
    let there = vec![node(1, None, Role::User), node(2, Some(1), Role::Assistant)];
    open_workspace(&wb, cx, 1, &there);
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

/// It goes out with what was picked for it, not with what the chat ran on before.
#[gpui::test]
fn a_held_message_keeps_its_picks_while_another_workspace_is_open(cx: &mut TestAppContext) {
    let (wb, cx) = busy_live(cx);
    let picked = clerse_protocol::TurnOptions {
        account_id: Some(2),
        model: Some("opus".into()),
        ..Default::default()
    };
    wb.update(cx, |t, _| t.controls.seed(1, picked.clone()));
    cx.simulate_input("then run the tests");
    cx.simulate_keystrokes("enter");
    let mut other = node(20, None, Role::User);
    other.project_id = 2;
    open_workspace(&wb, cx, 2, &[other]);
    sent(&wb, cx);
    let there = [node(1, None, Role::User), node(2, Some(1), Role::Assistant)];
    open_workspace(&wb, cx, 1, &there);
    let calls = sent(&wb, cx);
    let options = calls.iter().find_map(|c| match c {
        Call::TurnSend { options, .. } => Some(options),
        _ => None,
    });
    assert_eq!(options, Some(&picked), "{calls:?}");
    let next = wb.read_with(cx, |t, _| t.controls.options(1));
    assert_eq!(next, picked, "and so does the next one");
}

/// A chat beside [`busy_live`]'s: 10 asks, 11 answers.
fn second_chat(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        for (id, parent, role) in [(10, None, Role::User), (11, Some(10), Role::Assistant)] {
            let node = node(id, parent, role);
            l.model.apply(Event::NodeCreated { node });
        }
        l.dirty = true;
    });
    draw(cx);
}

/// Goes to the chat of `node`, its text box open.
fn go_to(wb: &Entity<Workbench>, cx: &mut VisualTestContext, node: i64) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| l.model.select(Some(node)))
    });
    draw(cx);
}

fn answer(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    call: &Call,
    result: Result<serde_json::Value, clerse_protocol::ErrorCode>,
) {
    let result = result.map_err(|code| clerse_protocol::RpcError::new(code, "no"));
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let next = l.model.on_response(call, result);
            l.send_all(next);
        })
    });
    draw(cx);
}

fn turns(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<Call> {
    let mut calls = sent(wb, cx);
    calls.retain(|c| matches!(c, Call::TurnSend { .. }));
    calls
}

fn attach(wb: &Entity<Workbench>, cx: &mut VisualTestContext, name: &str) {
    let a = clerse_protocol::AttachmentInput {
        kind: clerse_protocol::AttachmentKind::File,
        name: name.into(),
        media_type: None,
        data: name.into(),
    };
    wb.update_in(cx, |t, w, cx| t.with_live(w, cx, |l| l.model.attach(a)));
    draw(cx);
}

/// The names of the files over the text box, and of those a turn carries.
fn files(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<String> {
    wb.read_with(cx, |t, _| {
        (t.live_ref().unwrap().model.attachments.iter())
            .map(|a| a.name.clone())
            .collect()
    })
}

fn files_of(turn: &Call) -> Vec<&str> {
    let Call::TurnSend { attachments, .. } = turn else {
        panic!("{turn:?}")
    };
    attachments.iter().map(|a| a.name.as_str()).collect()
}

/// REV2 D3: a held message the daemon refuses goes to the box of its own chat, in front of what is
/// typed there, with its files; not to the chat that is selected by now.
#[gpui::test]
fn a_refused_held_message_goes_back_to_its_own_chat(cx: &mut TestAppContext) {
    let (wb, cx) = busy_live(cx);
    second_chat(&wb, cx);
    attach(&wb, cx, "a.rs");
    cx.simulate_input("delete the old files");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("typed in A");
    go_to(&wb, cx, 11);
    cx.simulate_input("typed in B");
    turn_ends(&wb, cx, done());
    let turn = turns(&wb, cx).remove(0);
    answer(&wb, cx, &turn, Err(clerse_protocol::ErrorCode::Busy));
    assert_eq!(box_text(&wb, cx), "typed in B");
    assert!(files(&wb, cx).is_empty());
    go_to(&wb, cx, 2);
    assert_eq!(box_text(&wb, cx), "delete the old files\n\ntyped in A");
    assert_eq!(files(&wb, cx), ["a.rs"]);
}

/// The same while its workspace is not even open: it waits for it.
#[gpui::test]
fn a_refused_message_of_another_workspace_waits_for_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("go on");
    cx.simulate_keystrokes("enter");
    let turn = turns(&wb, cx).remove(0);
    let open = |cx: &mut VisualTestContext, project_id, nodes: serde_json::Value| {
        wb.update(cx, |t, _| {
            drop(t.live_mut().unwrap().model.open_project(project_id))
        });
        answer(&wb, cx, &Call::NodeList { project_id }, Ok(nodes));
    };
    let mut other = node(20, None, Role::User);
    other.project_id = 2;
    open(cx, 2, json!([other]));
    answer(&wb, cx, &turn, Err(clerse_protocol::ErrorCode::Busy));
    assert_eq!(box_text(&wb, cx), "");
    let there = [node(1, None, Role::User), node(2, Some(1), Role::Assistant)];
    open(cx, 1, json!(there));
    assert_eq!(box_text(&wb, cx), "go on");
}

/// REV2 D3: a refused edit was kept where nobody saw it when something was typed meanwhile, and the
/// next Enter sent the draft in the edited message's place.
#[gpui::test]
fn a_refused_edit_over_a_draft_is_text_and_no_edit(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("typed");
    let edit = Call::TurnResend {
        node_id: 1,
        prompt: Some("edited".into()),
        options: Default::default(),
    };
    answer(&wb, cx, &edit, Err(clerse_protocol::ErrorCode::Busy));
    assert_eq!(box_text(&wb, cx), "edited\n\ntyped");
    let armed = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.resend);
    assert_eq!(armed, None);
}

/// REV2 D15: the files go with the message they were put on.
#[gpui::test]
fn files_go_with_their_message_and_stay_with_their_chat(cx: &mut TestAppContext) {
    let (wb, cx) = busy_live(cx);
    second_chat(&wb, cx);
    attach(&wb, cx, "a.rs");
    cx.simulate_input("why does this look wrong?");
    cx.simulate_keystrokes("enter");
    assert!(files(&wb, cx).is_empty(), "held with its message");
    turn_ends(&wb, cx, done());
    let turn = turns(&wb, cx).remove(0);
    assert_eq!(files_of(&turn), ["a.rs"]);
    // Put on in this chat, not sent: another chat does not get it.
    attach(&wb, cx, "b.rs");
    go_to(&wb, cx, 11);
    assert!(files(&wb, cx).is_empty());
    assert!(wb.read_with(cx, |t, _| t.controls.chips.is_empty()));
    cx.simulate_input("hello");
    cx.simulate_keystrokes("enter");
    assert!(files_of(&turns(&wb, cx).remove(0)).is_empty());
    go_to(&wb, cx, 2);
    assert_eq!(files(&wb, cx), ["b.rs"]);
    assert_eq!(wb.read_with(cx, |t, _| t.controls.chips.len()), 1);
}
