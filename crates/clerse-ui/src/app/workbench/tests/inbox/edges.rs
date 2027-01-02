use super::*;
use crate::app::workbench::tests::held::done_at;
use clerse_protocol::{Decision, ErrorCode, NodeStatus, RpcError};

fn answer(wb: &Entity<Workbench>, cx: Cx, call: &Call, with: Result<serde_json::Value, RpcError>) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let next = l.model.on_response(call, with);
            l.send_all(next);
            l.dirty = true;
        });
    });
    draw(cx);
}

fn status(wb: &Entity<Workbench>, cx: Cx) -> String {
    wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone())
}

#[gpui::test]
fn removing_what_was_just_taken_is_no_error_and_all_else_is_told(cx: &mut TestAppContext) {
    let (wb, cx) = three_chats(cx);
    talk_is(&wb, cx, "off");
    now(&wb, cx, inbox(&two()));
    click_on(cx, "waits-cut-7");
    let node = sent_message(3, 2, by_chat(Some(NOTES)).into());
    tell(&wb, cx, Event::NodeCreated { node });
    now(&wb, cx, inbox(&two()[1..]));
    let before = status(&wb, cx);
    let call = Call::MessageDelete { message_id: 7 };
    let late = RpcError::new(ErrorCode::BadRequest, "it does not wait any more");
    answer(&wb, cx, &call, Err(late));
    assert_eq!(status(&wb, cx), before);
    says_so(cx, "msg-from-3", "Release notes");
    assert!(!is_there(cx, "waits-cut-7"));
    let broken = RpcError::new(ErrorCode::Internal, "the disk is full");
    answer(&wb, cx, &call, Err(broken));
    assert_eq!(status(&wb, cx), "The disk is full");
    goes_out(&wb, cx);
    cx.simulate_keystrokes("escape u");
    assert_eq!(goes_out(&wb, cx), [], "what was removed does not come back");
}

#[gpui::test]
fn a_very_long_text_is_cut_before_it_is_laid_out(cx: &mut TestAppContext) {
    let (wb, cx) = three_chats(cx);
    let text = format!("\n\n**Bold** and `code` {}", "word ".repeat(4_000));
    let long = "A very long name of a chat that says all it does ".repeat(3);
    let node = titled(NOTES, &long);
    tell(&wb, cx, Event::NodeUpdated { node });
    now(&wb, cx, inbox(&[message(7, Some(NOTES), &text)]));
    let kept = wb.read_with(cx, |t, _| {
        t.live_ref().unwrap().model.inbox(1).unwrap().waiting[0]
            .says
            .chars()
            .count()
    });
    assert_eq!(kept, 300);
    let says = says(cx, "waits-text-7").unwrap();
    assert!(says.starts_with("**Bold**and`code`word"), "{says}");
    assert!(says.ends_with('\u{2026}'), "{says}");
    let at = |cx: Cx, name: &str| cx.debug_bounds(sel(name.into())).unwrap();
    let (tray, cut) = (at(cx, "waits-1"), at(cx, "waits-cut-7"));
    let (from, text) = (at(cx, "waits-from-7"), at(cx, "waits-text-7"));
    assert!(from.right() <= text.left() && text.right() <= cut.left());
    assert!(cut.right() <= tray.right());
}

#[gpui::test]
fn a_chat_of_another_folder_is_looked_up_once(cx: &mut TestAppContext) {
    let (wb, cx) = three_chats(cx);
    let there = 70;
    let waiting = [message(7, Some(there), "Done")];
    now(&wb, cx, inbox(&waiting));
    says_so(cx, "waits-from-7", "another chat");
    let ask = Call::MessageInbox { node_id: there };
    assert_eq!(goes_out(&wb, cx), std::slice::from_ref(&ask));
    now(&wb, cx, inbox(&waiting));
    assert_eq!(goes_out(&wb, cx), []);
    let of_it = ChatInbox {
        node_id: there,
        project_id: 2,
        ..inbox(&[])
    };
    answer(&wb, cx, &ask, Ok(json!(of_it)));
    let list = Call::NodeList { project_id: 2 };
    assert_eq!(goes_out(&wb, cx), std::slice::from_ref(&list));
    let mut node = titled(there, "Website");
    node.project_id = 2;
    answer(&wb, cx, &list, Ok(json!([node])));
    says_so(cx, "waits-from-7", "Website");
    click_on(cx, "waits-from-7");
    let project = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.project);
    assert_eq!(project, Some(2));
}

#[gpui::test]
fn a_chat_the_daemon_does_not_find_is_gone(cx: &mut TestAppContext) {
    let (wb, cx) = three_chats(cx);
    now(&wb, cx, inbox(&[message(7, Some(70), "Done")]));
    let gone = RpcError::new(ErrorCode::NotFound, "no such node");
    answer(&wb, cx, &Call::MessageInbox { node_id: 70 }, Err(gone));
    says_so(cx, "waits-from-7", "a chat that is gone");
    assert_eq!(status(&wb, cx), "");
}

fn chat_of_height(wb: &Entity<Workbench>, cx: Cx, h: f32) {
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let home = crate::canvas::section::Home::new((860., h), false);
        l.model.layout = Some(clerse_protocol::CanvasLayout {
            sections: vec![home.layout(1, (0., 0.))],
            ..Default::default()
        });
        l.dirty = true;
    });
    settle(wb, cx);
    look_at_chat(wb, cx);
}

#[gpui::test]
fn in_a_low_window_the_box_and_a_request_keep_their_place(cx: &mut TestAppContext) {
    let (wb, cx) = three_chats(cx);
    let all: Vec<_> = (1..=5).map(|id| message(id, Some(NOTES), "Part")).collect();
    let paused = ChatInbox {
        paused: Some(Pause::Stopped),
        ..inbox(&all)
    };
    for h in [900., 520., 400.] {
        chat_of_height(&wb, cx, 900.);
        now(&wb, cx, paused.clone());
        click_on(cx, "waits-more-1");
        advance_chats(cx, 1.);
        incoming(&wb, cx, request("r1", 1));
        chat_of_height(&wb, cx, h);
        let boxed = of_this_chat(cx, "composer-attach");
        let tray = cx.debug_bounds("waits-1").unwrap();
        let card = cx.debug_bounds("perm-card").unwrap();
        assert!(card.bottom() <= tray.top(), "{h}: {card:?} {tray:?}");
        assert!(tray.bottom() <= boxed.top(), "{h}: {tray:?} {boxed:?}");
        advance_chats(cx, 1.);
        cx.simulate_keystrokes("escape y");
        let said = responses(&sent(&wb, cx));
        assert_eq!(said, [("r1".to_string(), Decision::Allow)]);
        resolved(&wb, cx, "r1", true);
        now(&wb, cx, inbox(&[]));
        assert_eq!(of_this_chat(cx, "composer-attach"), boxed, "{h}");
    }
}

#[gpui::test]
fn the_switch_waits_until_the_daemon_says_how_it_is(cx: &mut TestAppContext) {
    let (wb, cx) = three_chats(cx);
    let plus = of_this_chat(cx, "composer-attach");
    click(cx, plus.center());
    opened(cx);
    assert_eq!(last_in_menu(&wb, cx), (FROM_CHATS, None));
    assert_eq!(goes_out(&wb, cx), [Call::MessageInbox { node_id: 1 }]);
    click_on(cx, "popover-row-4");
    assert_eq!(goes_out(&wb, cx), [], "the daemon has not said how it is");
    answer(
        &wb,
        cx,
        &Call::MessageInbox { node_id: 1 },
        Ok(json!(inbox(&[]))),
    );
    advance_chats(cx, 1.);
    assert_eq!(last_in_menu(&wb, cx), (FROM_CHATS, Some("on")));
}

#[gpui::test]
fn what_waits_grows_in_and_folds_away_while_the_box_stands(cx: &mut TestAppContext) {
    let (wb, cx) = three_chats(cx);
    let boxed = of_this_chat(cx, "composer-attach");
    let after = |cx: Cx, ms: u64| {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(ms));
        draw(cx);
        assert_eq!(of_this_chat(cx, "composer-attach"), boxed, "{ms}");
        cx.debug_bounds("waits-1").map(|b| f32::from(b.size.height))
    };
    let all = [two().to_vec(), two()[1..].to_vec()];
    for waiting in all {
        tell(
            &wb,
            cx,
            Event::ChatInboxUpdated {
                inbox: inbox(&waiting),
            },
        );
        let (early, full) = (after(cx, 60).unwrap(), after(cx, 200).unwrap());
        assert!(0. < early && early < full, "{early} {full}");
        assert_eq!(after(cx, 500), Some(full), "it has come to rest");
        tell(&wb, cx, Event::ChatInboxUpdated { inbox: inbox(&[]) });
        let late = after(cx, 60).unwrap();
        assert!(0. < late && late < full, "{late} {full}");
        assert_eq!(after(cx, 200), None, "nothing is left of it");
    }
}

#[gpui::test]
fn a_message_of_another_chat_slides_in_once_and_not_with_his_own_queue(cx: &mut TestAppContext) {
    let (wb, cx) = three_chats(cx);
    talk_is(&wb, cx, "off");
    let top = |cx: Cx, name: String| cx.debug_bounds(sel(name)).map(|b| f32::from(b.top()));
    let below_his_first = |cx: Cx| {
        let his = (0..4).find_map(|i| top(cx, format!("msg-1-{i}")));
        top(cx, "msg-from-4".into()).unwrap() - his.unwrap()
    };
    let node = sent_message(3, 2, None);
    tell(&wb, cx, Event::NodeCreated { node });
    advance_chats(cx, 1.);
    let node = sent_message(4, 3, by_chat(Some(DOCS)).into());
    tell(&wb, cx, Event::NodeCreated { node });
    draw(cx);
    let first = below_his_first(cx);
    advance_chats(cx, 1.);
    let rest = below_his_first(cx);
    assert!(first > rest + 20., "it slides up: {first} {rest}");

    let mut reply = said(5, Some(4), Role::Assistant, "They are fine");
    reply.status = NodeStatus::Streaming;
    tell(&wb, cx, Event::NodeCreated { node: reply });
    cx.simulate_keystrokes("enter");
    cx.simulate_input("Then run the tests");
    cx.simulate_keystrokes("enter");
    advance_chats(cx, 1.);
    assert_eq!(goes_out(&wb, cx), [], "it waits in his own queue");
    tell(&wb, cx, done_at(5));
    let sends = goes_out(&wb, cx);
    assert!(
        matches!(&sends[..], [Call::TurnSend { prompt, .. }] if prompt == "Then run the tests"),
        "{sends:?}"
    );
    for ms in [0, 60, 400] {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(ms));
        draw(cx);
        assert_eq!(below_his_first(cx), rest, "{ms}");
    }
}
