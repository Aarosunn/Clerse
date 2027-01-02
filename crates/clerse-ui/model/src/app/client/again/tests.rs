use clerse_protocol::*;
use proptest::prelude::*;
use serde_json::{Value, json};

use crate::hub::live::{self, Click};
use stand_in::{App, StandIn};

mod stand_in;

const CANNOT_TELL: &str = "Clerse can't tell whether this arrived. Look before you send it again.";

fn is_send(call: &Call) -> bool {
    matches!(call, Call::TurnSend { .. })
}

fn is_stop(call: &Call) -> bool {
    matches!(call, Call::TurnCancel { .. })
}

fn is_answer(call: &Call) -> bool {
    matches!(call, Call::PermissionRespond { .. })
}

fn ids(requests: &[&Request]) -> Vec<u64> {
    requests.iter().map(|r| r.id).collect()
}

fn drops(request: &Request) -> bool {
    request.once.as_ref().is_some_and(|o| o.drop)
}

fn asks(input: &str) -> PermissionRequest {
    serde_json::from_value(json!({
        "request_id": "2:1", "project_id": 1, "node_id": 2, "tool_name": "Bash",
        "tool_use_id": "t1", "input": {"command": input}, "deadline_ms": 5
    }))
    .unwrap()
}

fn allow() -> Call {
    answer(Decision::Allow)
}

fn answer(decision: Decision) -> Call {
    Call::PermissionRespond {
        request_id: "2:1".into(),
        decision,
        updated_input: None,
        message: None,
    }
}

fn clicks(app: &mut App, call: Call) {
    app.live.model.answer_sent(&call);
    app.live.send_all(vec![call]);
}

#[test]
fn a_message_cut_before_its_answer_comes_again_with_the_same_id_and_is_there_once() {
    let mut daemon = StandIn::new();
    let mut app = App::open(&mut daemon);
    app.says("hello");
    app.cut_before_the_answer(&mut daemon);
    daemon.starts_again();
    app.comes_back(&mut daemon);
    let sent = daemon.heard_of(is_send);
    assert_eq!(sent.len(), 2, "it came again");
    assert_eq!(sent[0], sent[1], "the same id, `since` and words");
    assert_eq!(daemon.texts(), ["hello"]);
    let m = &app.live.model;
    let shown = m.nodes.iter().filter(|n| n.content.text == "hello").count();
    assert_eq!((shown, app.back_in_the_box().len()), (1, 0));
}

#[test]
fn what_did_not_arrive_arrives_in_its_old_order_and_before_anything_new() {
    let mut daemon = StandIn::new();
    let mut app = App::open(&mut daemon);
    app.says("one");
    app.says("two");
    app.cut_before_it_arrives();
    assert_eq!(daemon.texts(), [""; 0]);
    app.connects(&daemon);
    app.says("three");
    app.cut_before_it_arrives();
    app.comes_back(&mut daemon);
    assert_eq!(daemon.texts(), ["one", "two", "three"]);
    assert_eq!(app.back_in_the_box(), [""; 0]);
}

#[test]
fn a_message_of_an_app_that_ended_is_only_asked_about() {
    for arrived in [true, false] {
        let mut daemon = StandIn::new();
        let mut app = App::open(&mut daemon);
        app.says("hello");
        match arrived {
            true => app.cut_before_the_answer(&mut daemon),
            false => app.cut_before_it_arrives(),
        }
        let mut app = app.starts_again(&mut daemon);
        app.settles(&mut daemon);
        let sent = daemon.heard_of(is_send);
        let last = *sent.last().expect("it is asked about");
        assert!(drops(last), "a start sends nothing by itself");
        assert!(sent.iter().all(|r| r.id == last.id));
        let (there, back) = (daemon.texts(), app.back_in_the_box());
        match arrived {
            true => assert_eq!((there, back), (vec!["hello"], vec![])),
            false => assert_eq!((there, back), (vec![], vec!["hello"])),
        }
    }
}

#[test]
fn an_answer_goes_again_only_to_the_request_that_was_shown() {
    for (arrives, now, goes_again) in [
        (false, asks("ls"), true),
        (false, asks("rm -r ."), false),
        (true, asks("rm -r ."), false),
    ] {
        let mut daemon = StandIn::new();
        daemon.waiting = vec![asks("ls")];
        let mut app = App::open(&mut daemon);
        clicks(&mut app, allow());
        match arrives {
            true => app.cut_before_the_answer(&mut daemon),
            false => app.cut_before_it_arrives(),
        }
        daemon.waiting = vec![PermissionRequest {
            deadline_ms: Some(9),
            ..now.clone()
        }];
        app.comes_back(&mut daemon);
        let sent = daemon.heard_of(is_answer);
        assert_eq!(sent.len(), usize::from(arrives) + usize::from(goes_again));
        assert_eq!(daemon.answered.len(), usize::from(arrives || goes_again));
        let waits = app.live.model.permissions.iter().map(|p| &p.input);
        let waits: Vec<_> = waits.collect();
        match goes_again {
            true => assert!(waits.is_empty(), "the card is answered"),
            false => assert_eq!(waits, [&now.input], "the card of the other one waits"),
        }
    }
}

fn allowed_and_cut() -> (StandIn, App) {
    let mut daemon = StandIn::new();
    daemon.waiting = vec![asks("rm -r .")];
    let mut app = App::open(&mut daemon);
    clicks(&mut app, allow());
    app.cut_before_it_arrives();
    (daemon, app)
}

fn presses_in_the_hub(app: &mut App, keys: &[&str]) {
    app.live.model.with_menu(|menu, live| {
        live::click(menu, live, Click::Waiting);
        for key in keys {
            live::key(menu, live, key);
        }
    });
}

#[test]
fn an_answer_changed_without_a_connection_ends_the_older_one() {
    let (mut daemon, mut app) = allowed_and_cut();
    clicks(&mut app, answer(Decision::Deny));
    assert_eq!(app.live.model.status, "not connected");
    app.comes_back(&mut daemon);
    assert_eq!(daemon.answered, []);
    assert_eq!(app.live.model.permissions.len(), 1, "the card asks again");
}

#[test]
fn of_two_answers_that_were_lost_only_the_newer_one_goes_again() {
    let (mut daemon, mut app) = allowed_and_cut();
    app.connects(&daemon);
    clicks(&mut app, answer(Decision::Deny));
    app.cut_before_it_arrives();
    app.comes_back(&mut daemon);
    let denied = (json!({"command": "rm -r ."}), Decision::Deny);
    assert_eq!(daemon.answered, [denied]);
    assert!(app.live.model.permissions.is_empty());
}

#[test]
fn an_answer_in_the_hub_ends_the_older_one_before_it_goes_out() {
    let mut went = vec![];
    for (keys, late) in [(&["n"][..], false), (&["n"], true), (&["n", "u"], false)] {
        let (mut daemon, mut app) = allowed_and_cut();
        presses_in_the_hub(&mut app, keys);
        if late {
            app.live.model.on_late();
        }
        app.comes_back(&mut daemon);
        match daemon.answered[..] {
            [] => assert_eq!(app.live.model.permissions.len(), 1),
            _ => went.push((keys, late)),
        }
    }
    assert_eq!(went, [], "the older answer went out");
}

#[test]
fn an_answer_in_the_hub_ends_one_that_is_still_on_its_way() {
    let mut daemon = StandIn::new();
    daemon.waiting = vec![asks("rm -r .")];
    let mut app = App::open(&mut daemon);
    clicks(&mut app, allow());
    presses_in_the_hub(&mut app, &["n"]);
    app.cut_before_it_arrives();
    app.comes_back(&mut daemon);
    assert_eq!(daemon.answered, []);
}

#[test]
fn a_reply_is_stopped_once_however_often_stop_was_clicked() {
    let mut daemon = StandIn::new();
    daemon.replies_go_on = true;
    let mut app = App::open(&mut daemon);
    app.says("hello");
    app.settles(&mut daemon);
    let node_id = Some(daemon.nodes.last().unwrap().id);
    clicks(&mut app, Call::TurnCancel { node_id });
    app.cut_before_it_arrives();
    app.connects(&daemon);
    clicks(&mut app, Call::TurnCancel { node_id });
    app.settles(&mut daemon);
    assert_eq!(ids(&daemon.heard_of(is_stop)).len(), 2);
    assert_eq!(daemon.stopped.len(), 1);
    let told = app.told.iter().any(|t| t == "That did not arrive: stop");
    assert!(!told, "the second click did arrive");
}

#[test]
fn a_refusal_of_what_came_again_is_shown_and_it_is_not_sent_a_third_time() {
    let mut daemon = StandIn::new();
    let mut app = App::open(&mut daemon);
    daemon.refuses_next = Some(ErrorCode::Busy);
    app.says("hello");
    app.cut_before_the_answer(&mut daemon);
    app.comes_back(&mut daemon);
    assert_eq!(daemon.heard_of(is_send).len(), 2);
    assert_eq!(app.live.model.status, "Words of the daemon");
    assert_eq!(app.back_in_the_box(), ["hello"]);
    app.cut_before_it_arrives();
    app.comes_back(&mut daemon);
    assert_eq!(daemon.heard_of(is_send).len(), 2);
    assert_eq!(daemon.texts(), [""; 0]);
}

#[test]
fn keys_for_a_terminal_are_never_sent_again() {
    let keys = json!({"shell": "0f1e", "data": "bHMK", "answer": false});
    let keys = json!({"method": "terminal.write", "params": keys});
    let keys: Call = serde_json::from_value(keys).unwrap();
    let mut daemon = StandIn::new();
    let mut app = App::open(&mut daemon);
    app.live.ask(vec![keys.clone()]);
    app.says("hello");
    app.cut_before_it_arrives();
    app.connects(&daemon);
    let mut again = app.live.unanswered().map(|(_, call)| call);
    assert!(again.all(|call| *call != keys));
}

#[test]
fn what_changes_something_says_since_when_and_nothing_else_does() {
    let mut daemon = StandIn::new();
    let mut app = App::open(&mut daemon);
    let calls = [
        json!({"method": "turn.cancel", "params": {"node_id": 2}}),
        json!({"method": "chat.update", "params": {"node_id": 1, "title": "a", "by": "owner"}}),
        json!({"method": "terminal.write", "params": {"shell": "0f1e", "data": "", "answer": false}}),
        json!({"method": "terminal.resize", "params": {"shell": "0f1e", "cols": 80, "rows": 24}}),
        json!({"method": "node.delete", "params": {"node_id": 1}}),
    ];
    let calls = calls.map(|c| serde_json::from_value(c).unwrap());
    app.says("hello");
    app.live.ask(calls.into());
    app.settles(&mut daemon);
    assert_eq!(daemon.wrongly_marked, [""; 0]);
}

#[test]
fn a_click_that_did_not_arrive_is_told_and_not_done() {
    let delete = Call::NodeDelete { node_id: 1 };
    for arrived in [true, false] {
        let mut daemon = StandIn::new();
        let mut app = App::open(&mut daemon);
        clicks(&mut app, delete.clone());
        match arrived {
            true => app.cut_before_the_answer(&mut daemon),
            false => app.cut_before_it_arrives(),
        }
        app.comes_back(&mut daemon);
        let asked = daemon.heard_of(|c| *c == delete);
        assert!(drops(asked.last().expect("it is asked about")));
        let told = app.live.model.status == "That did not arrive: delete a branch";
        let is_there = daemon.nodes.iter().any(|n| n.id == 1);
        assert_eq!((told, is_there), (!arrived, !arrived));
    }
}

#[test]
fn a_stop_that_did_not_arrive_goes_out_anew_only_to_the_reply_it_was_for() {
    for runs_on in [true, false] {
        let mut daemon = StandIn::new();
        daemon.replies_go_on = true;
        let mut app = App::open(&mut daemon);
        app.says("hello");
        app.settles(&mut daemon);
        let reply = daemon.nodes.last().unwrap().id;
        let stop = Call::TurnCancel {
            node_id: Some(reply),
        };
        clicks(&mut app, stop);
        app.cut_before_it_arrives();
        if !runs_on {
            daemon.ends_replies();
            daemon.says("somebody else");
        }
        app.comes_back(&mut daemon);
        let stops = ids(&daemon.heard_of(is_stop));
        match runs_on {
            true => {
                assert_eq!(stops.len(), 2);
                assert_ne!(stops[0], stops[1], "the first id is spent");
                assert_eq!(daemon.stopped, [reply]);
            }
            false => {
                assert_eq!((stops.len(), daemon.stopped.len()), (1, 0));
                assert_eq!(app.live.model.status, "That did not arrive: stop");
            }
        }
    }
}

#[test]
fn a_message_nobody_can_tell_about_is_back_in_its_box_and_not_sent_again() {
    let mut daemon = StandIn::new();
    let mut app = App::open(&mut daemon);
    app.says("hello");
    app.cut_before_the_answer(&mut daemon);
    let id = daemon.heard_of(is_send)[0].id;
    daemon.ends_in_the_middle_of(id);
    app.comes_back(&mut daemon);
    assert_eq!(app.back_in_the_box(), ["hello"]);
    assert_eq!(app.live.model.status, CANNOT_TELL);
    assert_eq!(ids(&daemon.heard_of(is_send)), [id, id]);
}

#[test]
fn an_id_that_was_another_request_s_is_replaced_once() {
    let mut daemon = StandIn::new();
    let mut app = App::open(&mut daemon);
    daemon.takes_the_next_id_for_another_request();
    app.says("hello");
    app.settles(&mut daemon);
    let sent = ids(&daemon.heard_of(is_send));
    assert_eq!(sent.len(), 2);
    assert_ne!(sent[0], sent[1]);
    assert_eq!(daemon.texts(), ["hello"]);
    assert_eq!(app.back_in_the_box(), [""; 0]);
}

#[test]
fn the_first_message_of_a_chat_outlives_a_cut_while_the_chat_is_made() {
    for arrived in [true, false] {
        let mut daemon = StandIn::new();
        daemon.nodes.clear();
        let mut app = App::open(&mut daemon);
        let calls = app.live.model.submit("a new chat");
        assert!(matches!(calls[..], [Call::BranchCreate { .. }]));
        app.live.send_all(calls);
        match arrived {
            true => app.cut_before_the_answer(&mut daemon),
            false => app.cut_before_it_arrives(),
        }
        app.comes_back(&mut daemon);
        assert_eq!(daemon.texts(), ["a new chat"]);
        let chats = daemon.nodes.iter().filter(|n| n.parent_id.is_none());
        assert_eq!(chats.count(), 1);
    }
}

#[test]
fn a_daemon_that_does_not_do_things_once_gets_nothing_a_second_time() {
    for arrived in [true, false] {
        let mut daemon = StandIn::new();
        daemon.once = false;
        let mut app = App::open(&mut daemon);
        app.says("hello");
        match arrived {
            true => app.cut_before_the_answer(&mut daemon),
            false => app.cut_before_it_arrives(),
        }
        app.comes_back(&mut daemon);
        assert_eq!(daemon.heard_of(is_send).len(), usize::from(arrived));
        let back: &[&str] = if arrived { &[] } else { &["hello"] };
        assert_eq!(app.back_in_the_box(), back);
    }
}

#[test]
fn a_daemon_that_cannot_do_it_any_more_gets_nothing_a_second_time() {
    for arrived in [true, false] {
        let mut daemon = StandIn::new();
        let mut app = App::open(&mut daemon);
        app.says("hello");
        match arrived {
            true => app.cut_before_the_answer(&mut daemon),
            false => app.cut_before_it_arrives(),
        }
        daemon.once = false;
        app.comes_back(&mut daemon);
        assert_eq!(daemon.heard_of(is_send).len(), usize::from(arrived));
        let back: &[&str] = if arrived { &[] } else { &["hello"] };
        assert_eq!(app.back_in_the_box(), back);
    }
}

#[test]
fn a_mode_that_did_not_arrive_gives_the_message_behind_it_back() {
    for arrived in [true, false] {
        let mut daemon = StandIn::new();
        let mut app = App::open(&mut daemon);
        let by = clerse_theme::components::PillClick::in_a_test();
        let mode = PermissionMode::Bypass;
        let calls = app.live.model.pick_mode(&by, 2, mode, None);
        app.live.send_all(calls);
        app.says("rm the build folder");
        assert_eq!(app.is_waiting(), 1, "the message waits for the mode");
        match arrived {
            true => app.cut_before_the_answer(&mut daemon),
            false => app.cut_before_it_arrives(),
        }
        app.comes_back(&mut daemon);
        let (there, back) = (daemon.texts(), app.back_in_the_box());
        match arrived {
            true => assert_eq!((there, back), (vec!["rm the build folder"], vec![])),
            false => assert_eq!((there, back), (vec![], vec!["rm the build folder"])),
        }
    }
}

#[test]
fn an_old_entry_without_a_place_is_looked_for_in_the_list() {
    let mut daemon = StandIn::new();
    let mut app = App::open(&mut daemon);
    app.says("hello");
    app.cut_before_it_arrives();
    let mut sent = json!(app.live.sent_unanswered()[0].1);
    sent.as_object_mut().unwrap().remove("since");
    let mut app = App::open(&mut daemon);
    app.live.sent_before(serde_json::from_value(sent).unwrap());
    app.settles(&mut daemon);
    assert_eq!(app.back_in_the_box(), ["hello"]);
    assert_eq!(daemon.heard_of(is_send).len(), 0);
}

#[derive(Debug, Clone)]
enum Does {
    Says,
    Deletes,
    Answers,
    AsksAnother,
    Arrives,
    Hears,
    Cut,
    DaemonStarts,
    DaemonEndsInTheMiddle,
    AppStarts,
    Refuses,
    UsedId,
    ComesBack,
}

fn does_more() -> impl Strategy<Value = Does> {
    prop_oneof![
        3 => does(),
        1 => prop_oneof![Just(Does::Deletes), Just(Does::Answers), Just(Does::AsksAnother)],
    ]
}

fn does() -> impl Strategy<Value = Does> {
    prop_oneof![
        5 => Just(Does::Says),
        8 => Just(Does::Arrives),
        6 => Just(Does::Hears),
        4 => Just(Does::Cut),
        1 => Just(Does::DaemonStarts),
        1 => Just(Does::DaemonEndsInTheMiddle),
        1 => Just(Does::AppStarts),
        1 => Just(Does::Refuses),
        1 => Just(Does::UsedId),
        6 => Just(Does::ComesBack),
    ]
}

const FIRST_CHAT: NodeId = 1_000;

fn chat(id: NodeId) -> Node {
    crate::test_support::node(id, None, Role::User)
}

fn each_thing_is_done_once_or_told(all: &[Does]) -> Result<(), TestCaseError> {
    let mut daemon = StandIn::new();
    daemon.nodes.extend((0..40).map(|i| chat(FIRST_CHAT + i)));
    daemon.waiting = vec![asks("question 0")];
    let mut asked = 1;
    let mut answered: Vec<(Value, Decision)> = vec![];
    let mut checked = 0;
    let mut deleted = vec![];
    let mut forgotten = vec![];
    let mut app = App::open(&mut daemon);
    let mut said: Vec<String> = vec![];
    let mut unsure: Vec<String> = vec![];
    let mut may_be_back: Vec<String> = vec![];
    let mut answers: Vec<String> = vec![];
    for does in all {
        let on = app.is_connected();
        match does {
            Does::Says => {
                said.push(format!("message {}", said.len()));
                if !on {
                    may_be_back.extend(said.last().cloned());
                }
                app.says(said.last().unwrap());
            }
            Does::Deletes => {
                let node_id = FIRST_CHAT + deleted.len() as NodeId;
                deleted.push(node_id);
                clicks(&mut app, Call::NodeDelete { node_id });
                app.told.push(app.live.model.status.clone());
            }
            Does::Answers if !app.live.unanswered().any(|(_, call)| is_answer(call)) => {
                let shown = app.live.model.permissions.first().map(|p| p.input.clone());
                let waits = daemon.waiting.first().map(|p| p.input.clone());
                if let Some(input) = shown.filter(|i| !on || Some(i) == waits.as_ref()) {
                    let decision = match answered.len() % 2 {
                        0 => Decision::Allow,
                        _ => Decision::Deny,
                    };
                    answered.push((input, decision));
                    clicks(&mut app, answer(decision));
                }
            }
            Does::AsksAnother if !on => {
                daemon.waiting = vec![asks(&format!("question {asked}"))];
                asked += 1;
            }
            Does::Arrives if on && app.is_waiting() > answers.len() => {
                answers.push(app.arrives(&mut daemon));
            }
            Does::Hears if on && !answers.is_empty() => app.hears(&answers.remove(0)),
            Does::Cut if on => {
                answers.clear();
                app.loses_the_line();
            }
            Does::DaemonStarts if !on => daemon.starts_again(),
            Does::DaemonEndsInTheMiddle if !on => {
                let last = daemon.heard.last().map(|r| (r.id, r.call.clone()));
                if let Some((id, Call::TurnSend { prompt, .. })) = last {
                    daemon.ends_in_the_middle_of(id);
                    unsure.push(prompt);
                }
            }
            Does::AppStarts if !on => {
                may_be_back.extend(said.iter().cloned());
                forgotten.extend(deleted.iter().copied());
                app = app.starts_again(&mut daemon);
            }
            Does::Refuses => daemon.refuses_next = Some(ErrorCode::Busy),
            Does::UsedId => daemon.takes_the_next_id_for_another_request(),
            Does::ComesBack if !on => app.connects(&daemon),
            _ => {}
        }
        for done in &daemon.answered[checked..] {
            let newest = answered.iter().rev().find(|(input, _)| *input == done.0);
            prop_assert_eq!(newest, Some(done), "the newest answer counts");
        }
        checked = daemon.answered.len();
    }
    if app.is_connected() {
        for answer in answers {
            app.hears(&answer);
        }
    } else {
        app.connects(&daemon);
    }
    app.settles(&mut daemon);
    for done in &daemon.answered[checked..] {
        let newest = answered.iter().rev().find(|(input, _)| *input == done.0);
        prop_assert_eq!(newest, Some(done), "the newest answer counts");
    }
    for (i, (input, _)) in daemon.answered.iter().enumerate() {
        prop_assert!(daemon.answered[..i].iter().all(|(other, _)| other != input));
    }
    let asks = app.live.model.permissions.iter().map(|p| &p.input);
    prop_assert!(asks.eq(daemon.waiting.iter().map(|p| &p.input)));
    for (i, chat) in daemon.deleted.iter().enumerate() {
        prop_assert!(!daemon.deleted[..i].contains(chat));
    }
    let is_told = app.told.iter().any(|told| {
        told.contains("delete a branch") || told == "Words of the daemon" || told == "not connected"
    });
    for chat in deleted {
        let is_done = daemon.deleted.contains(&chat);
        prop_assert!(is_done || is_told || forgotten.contains(&chat), "{chat}");
    }
    may_be_back.extend(daemon.refused.iter().chain(&unsure).cloned());
    let back = app.back_in_the_box();
    for text in &said {
        let there = daemon.texts().iter().filter(|t| *t == text).count();
        let back = back.iter().filter(|t| *t == text).count();
        prop_assert!(
            there <= 1 && back <= 1,
            "{text}: {there} there, {back} back"
        );
        prop_assert!(back == 0 || may_be_back.contains(text), "{text} is back");
        if !unsure.contains(text) {
            prop_assert_eq!(there + back, 1, "{}: {} there, {} back", text, there, back);
        } else {
            prop_assert!(there + back >= 1, "{text} is lost");
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 256,
        failure_persistence: None,
        ..Default::default()
    })]
    #[test]
    fn at_any_cut_each_message_is_there_once_or_back_in_the_box(
        all in prop::collection::vec(does(), 1..40)
    ) {
        each_thing_is_done_once_or_told(&all)?;
    }

    #[test]
    fn at_any_cut_each_click_and_answer_is_done_once_or_told(
        all in prop::collection::vec(does_more(), 1..60)
    ) {
        each_thing_is_done_once_or_told(&all)?;
    }
}
