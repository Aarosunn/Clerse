use crate::harness::*;
use clerse_protocol::{DaemonVersion, Event, MachineId};
use serde_json::{Value, json};
use tokio::time::timeout;

const APP: &str = "5f0c00000000000000000000000000e1";
const OTHER_APP: &str = "5f0c00000000000000000000000000e2";

async fn version(env: &Env) -> DaemonVersion {
    let first = env.client().await.first.unwrap();
    serde_json::from_value(first).unwrap()
}

async fn machine(env: &Env) -> MachineId {
    let machine = version(env).await.machine;
    machine.expect("the daemon names its machine").id
}

#[tokio::test]
async fn a_machine_keeps_its_id_and_no_client_can_set_it() {
    let mut env = Env::new("allow").await;
    let id = machine(&env).await;
    assert_ne!(machine(&Env::new("allow").await).await, id);
    let set = json!({"scope": "global", "key": "machine_id", "value": APP});
    let refused = env.client().await.try_ask("settings.set", set).await;
    assert_eq!(refused.unwrap_err().0, "bad_request");
    env.restart().await;
    assert_eq!(machine(&env).await, id);
}

#[tokio::test]
async fn the_first_answer_has_the_clock_of_the_daemon() {
    let env = Env::new("allow").await;
    let clock = || {
        let now = std::time::UNIX_EPOCH.elapsed().unwrap();
        now.as_millis() as i64
    };
    let before = clock();
    let now = version(&env).await.now.expect("the daemon says its time");
    assert!((before..=clock()).contains(&now), "{now}");
}

async fn app(env: &Env, client: Option<&str>) -> Client {
    let mut c = env.stranger().await;
    let mut params = json!({"key": env.key()});
    if let Some(client) = client {
        params["client"] = json!(client);
    }
    c.ask("daemon.version", params).await;
    c
}

async fn is_closed(c: &mut Client) {
    let end = async { while let Ok(Some(_)) = c.lines.next_line().await {} };
    timeout(WAIT, end).await.expect("it is closed");
}

#[tokio::test]
async fn a_new_connection_of_an_app_closes_its_older_one_and_no_other() {
    let env = Env::new("allow").await;
    let mut older = app(&env, Some(APP)).await;
    let mut others = [app(&env, Some(OTHER_APP)).await, app(&env, None).await];
    let mut newer = app(&env, Some(APP)).await;
    is_closed(&mut older).await;
    for c in others.iter_mut().chain([&mut newer]) {
        c.ask("project.list", json!({})).await;
    }
    let mut newest = app(&env, Some(APP)).await;
    is_closed(&mut newer).await;
    newest.ask("project.list", json!({})).await;
}

#[tokio::test]
async fn what_a_closed_connection_had_begun_is_finished_and_it_hears_no_more() {
    let env = Env::new("deny").await;
    let mut older = app(&env, Some(APP)).await;
    let (project, root) = older.setup(&env.proj()).await;
    older.start(root, "write").await.unwrap();
    let asked = older.control_request().await;
    let mut newer = app(&env, Some(APP)).await;
    is_closed(&mut older).await;
    newer
        .ask("events.subscribe", json!({"project_id": project}))
        .await;
    let no = json!({"request_id": asked.request_id, "decision": "deny"});
    newer.ask("permission.respond", no).await;
    let ended = |e: &Event| matches!(e, Event::Result { node_id, .. } if *node_id == asked.node_id);
    newer.wait_event(ended).await;
}

#[tokio::test]
async fn a_connection_that_reads_nothing_any_more_does_not_hold_up_the_new_one() {
    let env = Env::new("allow").await;
    let mut older = app(&env, Some(APP)).await;
    let long = json!({"scope": "global", "key": "long", "value": "x".repeat(4 << 20)});
    older.ask("settings.set", long).await;
    let get = json!({"id": 77, "method": "settings.get",
        "params": {"scope": "global", "key": "long"}});
    let asks = format!("{get}\n").repeat(3);
    tokio::io::AsyncWriteExt::write_all(&mut older.wr, asks.as_bytes())
        .await
        .unwrap();
    let mut newer = app(&env, Some(APP)).await;
    assert_ne!(newer.ask("project.list", json!({})).await, Value::Null);
    let mut heard = 0;
    let rest = async {
        while let Ok(Some(_)) = older.lines.next_line().await {
            heard += 1;
        }
    };
    timeout(WAIT, rest).await.expect("it is closed");
    assert!(heard < 3, "what it had not read was not kept for it");
}
