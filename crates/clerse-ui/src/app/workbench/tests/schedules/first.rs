use super::*;

fn an_empty_canvas(cx: &mut TestAppContext) -> (Entity<Workbench>, Cx<'_>) {
    let (wb, cx) = a_chat(cx);
    on_model(&wb, cx, |m| {
        m.nodes.clear();
        m.select(None);
    });
    super::super::side::settle(&wb, cx);
    sent_all(&wb, cx);
    (wb, cx)
}

fn asks_for_a_chat(wb: &Entity<Workbench>, cx: Cx) -> Call {
    let mut calls = sent_all(wb, cx);
    let never = |c: &Call| matches!(c, Call::ScheduleAdd { .. } | Call::TurnSend { .. });
    assert!(!calls.iter().any(never), "not before the chat is there");
    calls.retain(|c| matches!(c, Call::BranchCreate { .. }));
    assert_eq!(calls.len(), 1, "one chat");
    calls.remove(0)
}

#[gpui::test]
fn the_first_box_of_an_empty_canvas_can_send_later(cx: &mut TestAppContext) {
    let (wb, cx) = an_empty_canvas(cx);
    opens_later(&wb, cx, WORDS);
    press(cx, "later-kind: Tomorrow");
    press(cx, "later-go");
    let call = asks_for_a_chat(&wb, cx);
    answers(&wb, cx, &call, Err(no("no room")));
    assert_eq!(asked(&wb, cx), []);
    assert_eq!(boxed(&wb, cx), WORDS);
    assert!(said(&wb, cx).starts_with("Not set: no room"));

    opens_later(&wb, cx, WORDS);
    press(cx, "later-go");
    let call = asks_for_a_chat(&wb, cx);
    let mut chat = node(9, None, Role::User);
    chat.status = clerse_protocol::NodeStatus::Draft;
    answers(&wb, cx, &call, Ok(json!(chat)));
    let when = When::Once {
        at: utc("2027-01-05T14:00:00Z"),
    };
    let add = Call::ScheduleAdd {
        node_id: 9,
        text: WORDS.into(),
        when,
    };
    assert_eq!(asked(&wb, cx), std::slice::from_ref(&add));
    assert_eq!(boxed(&wb, cx), WORDS, "not before the daemon says yes");
    let new = Schedule {
        node_id: 9,
        ..schedule(1, when, utc("2027-01-05T14:00:00Z"))
    };
    hears(&wb, cx, std::slice::from_ref(&new));
    answers(&wb, cx, &add, Ok(json!(new)));
    assert_eq!(boxed(&wb, cx), "");
    assert_eq!(said(&wb, cx), "Goes tomorrow at 9:00 AM");
    assert!(is_there(cx, "later-count: 1"));
}

#[gpui::test]
fn a_first_chat_whose_answer_got_lost_keeps_the_words(cx: &mut TestAppContext) {
    for made in [false, true] {
        let (wb, cx) = an_empty_canvas(cx);
        opens_later(&wb, cx, WORDS);
        press(cx, "later-kind: Tomorrow");
        press(cx, "later-go");
        let call = asks_for_a_chat(&wb, cx);
        on_model(&wb, cx, |m| {
            m.on_closed("restart");
            m.on_lost(1, &call);
        });
        let calls = on_model(&wb, cx, Model::on_connected);
        let again = |c: &Call| matches!(c, Call::BranchCreate { .. } | Call::ScheduleAdd { .. });
        assert!(!calls.iter().any(again), "{calls:?}");
        let mut chat = node(9, None, Role::User);
        chat.status = clerse_protocol::NodeStatus::Draft;
        let nodes = if made { json!([chat]) } else { json!([]) };
        answers(&wb, cx, &Call::NodeList { project_id: 1 }, Ok(nodes));
        answers(&wb, cx, &Call::ScheduleList {}, Ok(json!([])));
        assert_eq!(asked(&wb, cx), []);
        assert_eq!(boxed(&wb, cx), WORDS);
        assert_eq!(said(&wb, cx), "Not set: the daemon did not answer");
    }
}
