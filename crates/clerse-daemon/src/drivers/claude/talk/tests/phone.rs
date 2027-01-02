use super::*;
use crate::drivers::remote::OnPhone;

fn answer(id: u64, answer: Value) -> Value {
    json!({"type": "control_response", "response": {"subtype": "success",
        "request_id": format!("clerse-remote-{id}"), "response": answer}})
}

fn on(chat: &mut Chat) {
    chat.talk.switch_remote(Switch::On, chat.now);
    chat.says(answer(1, json!({"remote_control_available": true})));
    chat.says(answer(
        2,
        json!({"session_url": "https://claude.ai/code/session_6"}),
    ));
    chat.says(json!({"type": "system", "subtype": "bridge_state", "state": "connected"}));
    assert!(chat.talk.is_reached());
    chat.wrote();
}

fn connected(tasks: &[&str]) -> Chat {
    let mut chat = Chat::new(tasks);
    on(&mut chat);
    chat
}

fn off(chat: &mut Chat) {
    let (done, _answer) = tokio::sync::oneshot::channel();
    chat.talk.switch_remote(Switch::Off(done), chat.now);
    chat.says(answer(3, Value::Null));
    assert!(!chat.talk.is_reached());
    chat.wrote();
}

fn command(id: &str, state: &str) -> Value {
    json!({"type": "command_lifecycle", "command_uuid": id, "state": state, "session_id": "s"})
}

fn comes(chat: &mut Chat, id: &str) {
    chat.says(command(id, "queued"));
    chat.says(command(id, "started"));
}

fn human() -> Value {
    result(Some(json!({"kind": "human"})))
}

fn sends(chat: &mut Chat, id: &str) {
    chat.talk.we_send(Some(id.into()));
    chat.send("ours");
}

fn stop_of_it() -> Value {
    json!({"type": "result", "subtype": "error_during_execution", "is_error": true,
        "terminal_reason": "aborted_streaming", "session_id": "s", "origin": {"kind": "human"}})
}

fn short(told: &[DriverEvent]) -> Vec<String> {
    let short = |e: &DriverEvent| match e {
        DriverEvent::Woken(Woke::Phone(m)) => Some(format!("phone {}", m.ids.join("+"))),
        DriverEvent::Woken(_) => Some("report".into()),
        DriverEvent::Text(t) => Some(t.clone()),
        DriverEvent::TurnEnd(t) => Some(format!("{:?}", t.end)),
        DriverEvent::OwnTurn { .. } => Some("own turn".into()),
        DriverEvent::Notice(_) => Some("notice".into()),
        _ => None,
    };
    told.iter().filter_map(short).collect()
}

fn taken(chat: &Chat) -> bool {
    chat.talk.remote.shown().is_phone_message_taken()
}

#[test]
fn the_recorded_messages_from_the_phone_are_whole_turns_and_nothing_is_interrupted() {
    let mut c = Chat::new(&[]);
    c.talk.switch_remote(Switch::On, c.now);
    c.wrote();
    let ids = [("init1", 1), ("rc1", 2)];
    let (mut told, mut wrote) = (vec![], vec![]);
    let text = include_str!("../../../../../tests/daemon/remote/phone.jsonl");
    let lines: Vec<Value> = (text.lines())
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let ours = (lines.iter())
        .rposition(|line| line["subtype"] == "init")
        .unwrap();
    for mut line in lines[..ours].iter().cloned() {
        let its = |(id, _): &&(&str, u64)| line["response"]["request_id"] == *id;
        if let Some((_, n)) = ids.iter().find(its) {
            line["response"]["request_id"] = format!("clerse-remote-{n}").into();
        }
        c.says(line);
        wrote.extend(c.wrote());
        told.extend(c.told());
    }
    let id = |n: u32| format!("phone 00000000-0000-4000-8000-0000000000{n:02}");
    let said = short(&told);
    let [first, hi, end, second, ran, over] = &said[..] else {
        panic!("{said:?}");
    };
    assert_eq!((first, second), (&id(9), &id(18)));
    assert!(hi.starts_with("Hi! What can I help") && ran.starts_with("I ran `touch hello.txt`"));
    assert_eq!((end.as_str(), over.as_str()), ("Completed", "Completed"));
    assert!(!wrote.contains(&"interrupt"), "{wrote:?}");
}

#[test]
fn in_a_connected_chat_a_turn_that_no_message_begins_is_still_ended() {
    for before in [
        vec![],
        vec![command("cron", "started")],
        vec![{
            let mut woken = command("p", "started");
            woken["wakeup_source"] = "cron".into();
            woken
        }],
    ] {
        let mut c = connected(&[]);
        before.into_iter().for_each(|line| c.says(line));
        c.says(init());
        assert_eq!(c.wrote(), ["interrupt"]);
        c.says(says("mine"));
        c.says(result(None));
        assert_eq!(short(&c.told()), ["own turn"]);
    }
}

#[test]
fn a_message_that_was_queued_while_connected_counts_and_a_later_one_is_ended_and_told() {
    let mut c = connected(&[]);
    c.says(command("p", "queued"));
    off(&mut c);
    c.says(command("p", "started"));
    c.says(init());
    c.says(human());
    assert_eq!(short(&c.told()), ["phone p", "Completed"]);
    assert!(c.wrote().is_empty());

    comes(&mut c, "late");
    c.says(init());
    assert_eq!(c.wrote(), ["interrupt"]);
    c.says(human());
    assert_eq!(short(&c.told()), ["notice", "own turn"]);
}

#[test]
fn a_message_that_comes_with_ours_runs_first_and_ours_is_answered_behind_it() {
    let mut c = connected(&[]);
    comes(&mut c, "p");
    sends(&mut c, "o");
    c.says(command("o", "queued"));
    c.says(init());
    c.says(says("to the phone"));
    c.says(human());
    c.says(command("p", "completed"));
    c.says(command("o", "started"));
    c.says(init());
    c.says(says("to us"));
    c.says(result(None));
    c.says(command("o", "completed"));
    assert_eq!(c.wrote(), ["user"]);
    let told = short(&c.told());
    assert_eq!(
        told,
        ["phone p", "to the phone", "own turn", "to us", "Completed"]
    );
}

#[test]
fn ours_taken_into_the_phones_turn_ends_with_it() {
    for started_first in [true, false] {
        let mut c = connected(&[]);
        comes(&mut c, "p");
        sends(&mut c, "o");
        if started_first {
            c.says(command("o", "started"));
            c.says(init());
        } else {
            c.says(init());
            c.says(command("o", "started"));
        }
        c.says(says("to both"));
        c.says(human());
        assert_eq!(short(&c.told()), ["phone p", "to both", "Completed"]);
        assert_eq!(c.wrote(), ["user"]);
        assert!(!c.talk.owes_turn());
    }
}

#[test]
fn a_message_taken_into_a_running_answer_begins_a_reply_of_its_own() {
    let mut c = connected(&[]);
    sends(&mut c, "o");
    c.says(command("o", "started"));
    c.says(init());
    c.says(says("to us"));
    c.says(command("p", "queued"));
    assert_eq!(short(&c.told()), ["to us"], "it shows when it starts");
    c.says(command("p", "started"));
    c.says(requesting());
    c.says(says("to the phone"));
    c.says(command("p", "completed"));
    c.says(result(None));
    let told = c.told();
    let expected = ["Completed", "phone p", "to the phone", "Completed"];
    assert_eq!(short(&told), expected);
    assert_eq!(c.wrote(), ["user"]);
    assert!(!c.talk.owes_turn());
}

#[test]
fn a_message_ended_without_an_answer_is_told_and_a_withdrawn_one_is_not() {
    for (state, expected) in [
        ("completed", &["phone p", "Completed"][..]),
        ("cancelled", &[]),
        ("refused", &["notice"]),
        ("discarded", &["notice"]),
    ] {
        let mut c = connected(&[]);
        comes(&mut c, "p");
        assert!(taken(&c));
        c.says(command("p", state));
        assert_eq!(short(&c.told()), expected);
        assert!(!c.talk.owes_turn());
    }
}

#[test]
fn stop_ends_the_phones_turn() {
    let mut c = connected(&[]);
    comes(&mut c, "p");
    c.says(init());
    assert!(matches!(c.talk.interrupt(c.now), Stop::Asked(_)));
    assert_eq!(c.wrote(), ["interrupt"]);
    c.says(stop_of_it());
    assert_eq!(short(&c.told()), ["phone p", "Interrupted"]);
    assert!(!c.talk.owes_turn());
}

#[test]
fn the_phones_turn_takes_no_report_away() {
    let mut c = connected(&["a"]);
    comes(&mut c, "p");
    c.says(init());
    c.ends("a");
    c.says(human());
    assert!(c.talk.owes_turn(), "the report of the command still comes");
}

#[test]
fn a_message_not_typed_by_a_person_is_ended() {
    let mut c = connected(&[]);
    comes(&mut c, "p");
    c.says(init());
    c.told();
    let message = Woke::Phone(FromPhone {
        ids: vec!["p".into()],
        session: None,
        text: None,
        files: vec![],
    });
    c.talk.events.push_back(DriverEvent::Woken(message));
    c.says(says("mine"));
    c.talk.not_from_phone(c.now);
    assert_eq!(c.wrote(), ["interrupt"]);
    c.says(result(None));
    assert_eq!(short(&c.told()), ["own turn"]);
}

#[test]
fn whether_a_message_waits_is_shown_until_it_is_told() {
    let mut c = connected(&[]);
    let state = |c: &Chat| {
        let remote = c.talk.remote.shown();
        match (remote.has_phone_message(), taken(c)) {
            (_, true) => OnPhone::IsTaken,
            (true, _) => OnPhone::Waits,
            (false, _) => OnPhone::Nothing,
        }
    };
    assert_eq!(state(&c), OnPhone::Nothing);
    c.says(command("p", "queued"));
    assert_eq!(state(&c), OnPhone::Waits);
    c.says(command("p", "started"));
    assert_eq!(state(&c), OnPhone::IsTaken);
    c.says(init());
    assert_eq!(state(&c), OnPhone::IsTaken);
    c.told();
    c.talk.note_phone();
    assert_eq!(state(&c), OnPhone::Nothing);
}

fn asks(chat: &mut Chat, id: &str, agent: Option<&str>) -> AskId {
    chat.says(
        json!({"type": "control_request", "request_id": id, "request": {
        "subtype": "can_use_tool", "tool_name": "Bash", "agent_id": agent,
        "input": {"command": "ls"}}}),
    );
    match chat.told().pop() {
        Some(DriverEvent::Ask(ask)) => ask.id,
        other => panic!("it asks: {other:?}"),
    }
}

fn takes_back(chat: &mut Chat, id: &str) -> Vec<DriverEvent> {
    chat.says(json!({"type": "control_cancel_request", "request_id": id}));
    chat.told()
}

fn in_a_turn(mut chat: Chat) -> Chat {
    chat.send("two");
    chat.says(init());
    chat.told();
    chat.wrote();
    chat
}

fn no_longer_asked(ask: AskId) -> DriverEvent {
    DriverEvent::YesNotSaid {
        ask,
        told_no: false,
        why: "Claude no longer asked this".into(),
    }
}

#[test]
fn an_ask_that_goes_in_a_connected_chat_was_answered_on_the_phone_whatever_we_said() {
    for ours in [None, Some(true), Some(false)] {
        let mut c = in_a_turn(connected(&[]));
        let (ask, other) = (asks(&mut c, "q", None), asks(&mut c, "other", None));
        if let Some(yes) = ours {
            assert!(c.talk.close_ask(ask, yes).is_some());
        }
        assert_eq!(takes_back(&mut c, "of another chat"), []);
        assert_eq!(takes_back(&mut c, "q"), [DriverEvent::PhoneAnswered(ask)]);
        assert_eq!(takes_back(&mut c, "q"), [], "{ours:?}: once");
        assert!(c.talk.close_ask(ask, true).is_none(), "no line for it");
        assert!(c.talk.close_ask(other, true).is_some(), "still open");
        assert!(c.wrote().is_empty());
    }
}

#[test]
fn an_ask_of_an_agent_is_answered_on_the_phone_after_the_next_message_too() {
    for ours in [None, Some(true)] {
        let mut c = connected(&["a"]);
        let ask = asks(&mut c, "q", Some("a"));
        if let Some(yes) = ours {
            c.talk.close_ask(ask, yes);
        }
        c.says(json!({"type": "control_cancel_request", "request_id": "q"}));
        c.send("two");
        assert_eq!(c.told(), [DriverEvent::PhoneAnswered(ask)]);
        let ask = asks(&mut c, "q2", Some("a"));
        if let Some(yes) = ours {
            c.talk.close_ask(ask, yes);
        }
        c.says(result(None));
        c.send("three");
        c.told();
        assert_eq!(takes_back(&mut c, "q2"), [DriverEvent::PhoneAnswered(ask)]);
    }
}

#[test]
fn an_ask_that_goes_by_a_stop_or_without_remote_control_was_not_answered_on_the_phone() {
    let never = |_: &mut Chat| {};
    let stop = |c: &mut Chat| assert!(matches!(c.talk.interrupt(c.now), Stop::Asked(_)));
    type Before = fn(&mut Chat);
    let cases: [(Chat, Before); 3] = [
        (Chat::new(&[]), never),
        (connected(&[]), stop),
        (connected(&[]), off),
    ];
    for (chat, before) in cases {
        let mut c = in_a_turn(chat);
        let open = asks(&mut c, "open", None);
        let (yes, no) = (asks(&mut c, "yes", None), asks(&mut c, "no", None));
        c.talk.close_ask(yes, true);
        c.talk.close_ask(no, false);
        before(&mut c);
        c.told();
        assert_eq!(takes_back(&mut c, "open"), [DriverEvent::AskGone(open)]);
        assert_eq!(takes_back(&mut c, "yes"), [no_longer_asked(yes)]);
        assert_eq!(takes_back(&mut c, "no"), []);
    }
}

#[test]
fn an_ask_after_a_stop_can_be_answered_on_the_phone_again() {
    let mut c = in_a_turn(connected(&[]));
    c.talk.interrupt(c.now);
    c.says(stop_of_it());
    let mut c = in_a_turn(c);
    let ask = asks(&mut c, "q", None);
    assert_eq!(takes_back(&mut c, "q"), [DriverEvent::PhoneAnswered(ask)]);
}
