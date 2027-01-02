use crate::harness::*;
use clerse_protocol::{ErrorCode, Event, Outcome};
use serde_json::{Value, json};

const RUN: &str = "c41a000000000000000000000000009e";
const UPLOAD: &str = "0123456789abcdef0123456789abcdef";

fn place() -> Value {
    json!({"run": RUN, "n": 88120})
}

async fn is_refused(c: &mut Client, asked: Value) {
    let says = is_refused_as(c, asked.clone(), ErrorCode::BadRequest).await;
    assert_eq!(says, "This daemon cannot do that yet.", "{asked}");
}

async fn is_refused_as(c: &mut Client, mut asked: Value, code: ErrorCode) -> String {
    asked["id"] = json!(3_921_740_012_345_678_u64);
    let answer = c.raw(&format!("{asked}\n")).await;
    assert_eq!(json!(answer.id), asked["id"]);
    match answer.outcome {
        Outcome::Error(e) => {
            assert_eq!(e.code, code, "{asked}");
            e.message
        }
        Outcome::Result(done) => panic!("{asked} was carried out: {done}"),
    }
}

#[tokio::test]
async fn each_call_for_another_machine_is_refused_with_the_same_words() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (project, _) = c.setup(&env.proj()).await;
    for (method, params) in [
        ("events.resume", json!({})),
        (
            "events.resume",
            json!({"project_id": project, "common": place(),
                "projects": [{"project_id": project, "after": place()}]}),
        ),
        (
            "picture.read",
            json!({"view_id": 1, "from": 0, "most": 16384}),
        ),
        ("dir.list", json!({})),
        ("dir.list", json!({"path": env.proj(), "hidden": true})),
        (
            "file.read",
            json!({"project_id": project, "path": "a.md", "from": 0, "most": 16384}),
        ),
        (
            "file.save",
            json!({"project_id": project, "path": "a.md", "upload": UPLOAD, "mark": "m"}),
        ),
        ("upload.begin", json!({"upload": UPLOAD, "bytes": 2})),
        (
            "upload.piece",
            json!({"upload": UPLOAD, "from": 0, "data": "aGk="}),
        ),
        ("upload.drop", json!({"upload": UPLOAD})),
    ] {
        is_refused(&mut c, json!({"method": method, "params": params})).await;
    }
}

async fn all_of(c: &mut Client, project: i64, root: i64) -> Vec<Value> {
    let of_project = json!({"project_id": project});
    let mut all = vec![
        c.ask("collection.list", json!({})).await,
        c.ask("message.inbox", json!({"node_id": root})).await,
    ];
    for list in ["canvas.get", "view.list", "node.list", "inbox.list_saved"] {
        all.push(c.ask(list, of_project.clone()).await);
    }
    all
}

#[tokio::test]
async fn an_old_call_with_a_new_field_is_refused_and_changes_nothing() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (project, root) = c.setup(&env.proj()).await;
    let note = json!({"kind": "note", "title": "idea", "text": "try x"});
    let view = json!({"project_id": project, "item": note});
    let view = c.ask("view.create", view).await["id"].clone();
    let saved = json!({"node_id": root, "text": "later"});
    let saved = c.ask("inbox.save", saved).await;
    let before = all_of(&mut c, project, root).await;

    let picture = json!({"kind": "image", "title": "p", "media_type": "image/png",
        "data_bytes": 70});
    let files = json!([{"kind": "file", "name": "a.txt", "data": "", "upload": UPLOAD}]);
    for (method, params) in [
        (
            "canvas.set",
            json!({"project_id": project, "layout": {"selected": root}, "seen": place()}),
        ),
        (
            "view.update",
            json!({"view_id": view, "item": {"kind": "note", "title": "new"}, "seen": place()}),
        ),
        ("view.update", json!({"view_id": view, "item": picture})),
        (
            "view.create",
            json!({"project_id": project, "item": picture}),
        ),
        (
            "turn.send",
            json!({"node_id": root, "prompt": "hi", "attachments": files}),
        ),
        (
            "message.post",
            json!({"node_id": root, "text": "hi", "attachments": files}),
        ),
        (
            "inbox.save",
            json!({"node_id": root, "text": "hi", "attachments": files}),
        ),
        (
            "inbox.update",
            json!({"saved_prompt_id": saved["id"], "version": saved["version"],
                "attachments": files}),
        ),
    ] {
        is_refused(&mut c, json!({"method": method, "params": params})).await;
    }
    for once in [
        json!({"since": place()}),
        json!({"since": place(), "drop": true}),
    ] {
        let add = json!({"method": "collection.add", "params": {"name": "Work"}, "once": once});
        is_refused_as(&mut c, add, ErrorCode::Unsure).await;
    }
    assert_eq!(all_of(&mut c, project, root).await, before);
}

#[tokio::test]
async fn a_stop_that_may_only_be_looked_up_is_refused_and_the_reply_runs_on() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    c.ask("turn.send", json!({"node_id": root, "prompt": "write"}))
        .await;
    let asked = c.control_request().await;
    let stop = json!({"method": "turn.cancel", "params": {"node_id": asked.node_id},
        "once": {"since": place(), "drop": true}});
    is_refused_as(&mut c, stop, ErrorCode::Unsure).await;
    let inbox = c.ask("inbox.list", json!({})).await;
    assert_eq!(inbox["pending"][0]["request_id"], json!(asked.request_id));
    let no = json!({"request_id": asked.request_id, "decision": "deny"});
    c.ask("permission.respond", no).await;
    let ended = |e: &Event| matches!(e, Event::Result { node_id, .. } if *node_id == asked.node_id);
    c.wait_event(ended).await;
}

#[tokio::test]
async fn a_client_that_says_who_it_is_gets_in_and_hears_of_nothing_that_is_not_done_yet() {
    let env = Env::new("allow").await;
    let mut c = env.stranger().await;
    let wrong = json!({"key": env.key(), "client": "me"});
    let refused = c.try_ask("daemon.version", wrong).await.unwrap_err();
    assert_eq!(refused.0, "bad_request", "{}", refused.1);
    let who = json!({"key": env.key(), "client": UPLOAD, "lean": true});
    let version = c.ask("daemon.version", who).await;
    assert_eq!(version["can"], json!(["once"]));
    for new in ["machine", "now", "lean", "locked"] {
        assert_eq!(version.get(new), None, "{version}");
    }
    c.ask("project.list", json!({})).await;
}

#[tokio::test]
async fn once_is_skipped_where_nothing_could_be_done_twice() {
    let env = Env::new("allow").await;
    let mut c = env.stranger().await;
    let once = json!({"since": place(), "drop": true});
    for (id, method, params) in [
        (1, "daemon.version", json!({"key": env.key()})),
        (2, "project.list", json!({})),
        (3, "usage.refresh", json!({})),
    ] {
        let asked = json!({"id": id, "method": method, "params": params, "once": once});
        let answer = c.raw(&format!("{asked}\n")).await;
        assert_eq!((answer.id, answer.again), (id, false));
        assert!(matches!(answer.outcome, Outcome::Result(_)), "{answer:?}");
    }
}
