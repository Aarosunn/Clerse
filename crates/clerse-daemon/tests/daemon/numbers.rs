use crate::harness::{Client, Env};
use clerse_protocol::{DaemonVersion, EventMsg, Place, ServerMsg};
use serde_json::json;

fn stands_at(c: &Client) -> Place {
    let first = c.first.clone().expect("it is open");
    let first: DaemonVersion = serde_json::from_value(first).unwrap();
    first
        .at
        .expect("the first answer says where the numbers stand")
}

async fn heard(c: &mut Client) -> EventMsg {
    loop {
        if let ServerMsg::Event(event) = c.read().await {
            return *event;
        }
    }
}

fn number(event: &EventMsg) -> u64 {
    event.n.expect("each event has its number")
}

async fn add_collections(c: &mut Client, names: &[&str]) {
    for name in names {
        c.ask("collection.add", json!({"name": name})).await;
    }
}

#[tokio::test]
async fn each_event_has_a_number_above_the_first_answer_and_every_window_hears_the_same() {
    let env = Env::new("allow").await;
    let (mut asks, mut hears) = (env.client().await, env.client().await);
    let mut last = stands_at(&hears);
    assert_eq!(last, stands_at(&asks), "nothing happened between");
    for name in ["Work", "Home", "Garden"] {
        let add = json!({"id": 9, "method": "collection.add", "params": {"name": name}});
        asks.raw(&format!("{add}\n")).await;
        let (own, other) = (heard(&mut asks).await, heard(&mut hears).await);
        assert_eq!(own, other);
        assert!(number(&own) > last.n, "{own:?} after {last:?}");
        last.n = number(&own);
    }
    let now = stands_at(&env.client().await);
    assert_eq!(now, last);
}

#[tokio::test]
async fn a_daemon_that_starts_again_begins_a_new_run_above_all_numbers_before() {
    let mut env = Env::new("allow").await;
    let mut c = env.client().await;
    add_collections(&mut c, &["Work", "Home"]).await;
    let before = stands_at(&env.client().await);
    env.restart().await;
    let after = stands_at(&env.client().await);
    assert_ne!(after.run, before.run);
    assert!(after.n > before.n, "{after:?} after {before:?}");
}

#[tokio::test]
async fn after_a_crash_no_number_is_given_a_second_time() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    add_collections(&mut c, &["Work", "Home"]).await;
    let mut crashed = env.as_after_a_crash();
    add_collections(&mut c, &["Garden"]).await;
    let given_since = stands_at(&env.client().await);
    crashed.start().await;
    let after = stands_at(&crashed.client().await);
    assert_ne!(after.run, given_since.run);
    assert!(after.n > given_since.n, "{after:?} after {given_since:?}");
}
