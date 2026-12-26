use super::*;
use crate::features::inbox;
use clerse_protocol::{Pause, TurnOptions};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_behind_a_message_pauses_its_inbox_and_no_other() {
    let words = |to| json!({"node_id": to, "text": "words"});
    for method in ["message.post", "message.go_on"] {
        let dir = tempfile::tempdir().unwrap();
        let (app, project, message, reply) = with_chat(&dir);
        let (_, other, _) = chat_in(&app);
        if method == "message.go_on" {
            inbox::post(&app, message, "words", &TurnOptions::default(), vec![]).unwrap();
        }
        let slot = app.claim_turn(Some(message), 1).unwrap();
        slot.writes(reply);
        let mut client = Client::of(&app).await;
        let held = hold(&app);
        let slow = json!({"project_id": project, "state": "active"});
        client.ask(1, "project.update", slow).await;
        client.ask(2, "message.post", words(other)).await;
        client.ask(3, method, words(message)).await;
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
