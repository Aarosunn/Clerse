use super::*;
use crate::features::{inbox, schedules};
use clerse_protocol::{Pause, TurnOptions, When};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_behind_a_message_pauses_its_inbox_and_no_other() {
    let words = |to| json!({"node_id": to, "text": "words"});
    for method in ["message.post", "message.go_on", "schedule.send"] {
        let dir = tempfile::tempdir().unwrap();
        let (app, project, message, reply) = with_chat(&dir);
        let (_, other, _) = chat_in(&app);
        if method == "message.go_on" {
            inbox::post(&app, message, "words", &TurnOptions::default(), vec![]).unwrap();
        }
        let mut asked = words(message);
        if method == "schedule.send" {
            let when = When::Once { at: i64::MAX };
            let later = schedules::add(&app, message, "words", when).unwrap();
            asked = json!({"schedule_id": later.id});
        }
        let slot = app.claim_turn(Some(message), 1).unwrap();
        slot.writes(reply);
        let mut client = Client::of(&app).await;
        let held = hold(&app);
        let slow = json!({"project_id": project, "state": "active"});
        client.ask(1, "project.update", slow).await;
        client.ask(2, "message.post", words(other)).await;
        client.ask(3, method, asked).await;
        let stop = json!({"node_id": reply});
        client.ask(4, "turn.cancel", stop).await;
        let stopped = tokio::time::timeout(LONG, slot.cancel.notified()).await;
        stopped.expect("at once");
        drop(held);
        while client.next().await != "4" {}
        let left = |head| {
            let inbox = app.store.chat_inbox(head).unwrap();
            (inbox.paused, inbox.waiting.len())
        };
        assert_eq!(left(message), (Some(Pause::Stopped), 1), "{method}");
        assert_eq!(left(other), (None, 1), "{method}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_pauses_the_inbox_of_the_reply_it_ends_also_when_nothing_waits_yet() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, message, reply) = with_chat(&dir);
    let (_, other, _) = chat_in(&app);
    let paused = |head| app.store.chat_inbox(head).unwrap().paused;
    let mut client = Client::of(&app).await;
    let stop = json!({"node_id": message});
    client.ask(1, "turn.cancel", stop.clone()).await;
    while client.next().await != "1" {}
    assert_eq!(paused(message), None, "nothing ran");
    let slot = app.claim_turn(Some(message), 2).unwrap();
    slot.writes(reply);
    let _runs_on = app.claim_turn(Some(other), 2).unwrap();
    client.ask(2, "turn.cancel", stop).await;
    while client.next().await != "2" {}
    drop(slot);
    assert_eq!(paused(message), Some(Pause::Stopped), "however it ends");
    assert_eq!(paused(other), None);
    inbox::post(&app, message, "words", &TurnOptions::default(), vec![]).unwrap();
    assert_eq!(paused(message), None, "the user goes on");
}

#[tokio::test]
async fn a_stop_right_behind_what_began_a_reply_pauses_its_inbox() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, message, reply) = with_chat(&dir);
    for began in [Started::Inbox(message), Started::Reply(reply)] {
        let slot = app.claim_turn(Some(message), 1).unwrap();
        slot.writes(reply);
        stop_started(&app, Some(message), &[began]).unwrap();
        assert!(is_stopped(&slot).await);
        drop(slot);
        let paused = app.store.chat_inbox(message).unwrap().paused;
        assert_eq!(paused, Some(Pause::Stopped));
        inbox::go_on(&app, message).unwrap();
    }
}
