use crate::harness::*;
use clerse_protocol::{ErrorCode, Event, Node, Outcome, Response, Role, ServerMsg};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;

pub(crate) const ID: u64 = 3_921_740_012_345_678;
const REFUSED_DONE: &str = "INSERT ON requests WHEN NEW.state = 'done'";

fn stands_at(c: &Client) -> Value {
    c.first.as_ref().expect("it is open")["at"].clone()
}

pub(crate) struct Asked {
    id: u64,
    since: Value,
    method: &'static str,
    params: Value,
}

impl Asked {
    pub(crate) fn new(c: &Client, id: u64, method: &'static str, params: Value) -> Self {
        let since = stands_at(c);
        Self {
            id,
            since,
            method,
            params,
        }
    }

    fn line(&self, drop: bool) -> String {
        let mut once = json!({"since": self.since});
        if drop {
            once["drop"] = json!(true);
        }
        let (id, method, params) = (self.id, self.method, &self.params);
        let line = json!({"id": id, "once": once, "method": method, "params": params});
        format!("{line}\n")
    }

    pub(crate) async fn by(&self, c: &mut Client) -> Response {
        self.answered(c, &self.line(false)).await
    }

    async fn dropped_by(&self, c: &mut Client) -> Response {
        self.answered(c, &self.line(true)).await
    }

    async fn answered(&self, c: &mut Client, line: &str) -> Response {
        let answer = c.raw(line).await;
        assert_eq!(answer.id, self.id);
        answer
    }

    pub(crate) async fn and_hangs_up(&self, mut c: Client) {
        c.wr.write_all(self.line(false).as_bytes()).await.unwrap();
    }
}

fn result(answer: &Response) -> &Value {
    match &answer.outcome {
        Outcome::Result(result) => result,
        Outcome::Error(e) => panic!("refused: {e:?}"),
    }
}

pub(crate) fn is_new(answer: &Response) -> &Value {
    assert!(!answer.again, "{answer:?}");
    result(answer)
}

pub(crate) fn is_again(answer: &Response) -> &Value {
    assert!(answer.again, "{answer:?}");
    result(answer)
}

pub(crate) fn is_error(answer: &Response, code: ErrorCode, again: bool) {
    match &answer.outcome {
        Outcome::Error(e) => assert_eq!((e.code, answer.again), (code, again), "{e:?}"),
        Outcome::Result(done) => panic!("{code:?} was expected, and it was done: {done}"),
    }
}

fn turn_ids(turn: &Value) -> [i64; 2] {
    ["user_node", "assistant_node"].map(|node| turn[node]["id"].as_i64().unwrap())
}

fn said(nodes: &[Node], text: &str) -> usize {
    let is_it = |n: &&Node| n.role == Role::User && n.content.text == text;
    nodes.iter().filter(is_it).count()
}

fn replies(nodes: &[Node]) -> usize {
    nodes.iter().filter(|n| n.role == Role::Assistant).count()
}

async fn ended(c: &mut Client, reply: i64) {
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == reply))
        .await;
}

async fn reply_begins(c: &mut Client) -> i64 {
    let is_reply =
        |e: &Event| matches!(e, Event::NodeCreated { node } if node.role == Role::Assistant);
    match c.wait_event(is_reply).await {
        Event::NodeCreated { node } => node.id,
        _ => unreachable!(),
    }
}

#[tokio::test]
async fn a_message_whose_answer_was_lost_is_sent_again_and_is_there_once_with_one_reply() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let gone = env.client().await;
    let send = json!({"node_id": root, "prompt": "hi"});
    let send = Asked::new(&gone, ID, "turn.send", send);
    send.and_hangs_up(gone).await;
    let reply = reply_begins(&mut c).await;
    ended(&mut c, reply).await;

    let again = send.by(&mut env.client().await).await;
    assert_eq!(turn_ids(is_again(&again)), [root, reply]);
    assert_eq!(result(&again)["assistant_node"]["status"], "done");
    let nodes = c.nodes(pid).await;
    assert_eq!((said(&nodes, "hi"), replies(&nodes)), (1, 1));
    assert_eq!(
        env.log().lines().filter(|l| l.starts_with("argv ")).count(),
        1
    );
}

#[tokio::test]
async fn a_request_that_never_arrived_is_carried_out_when_it_comes_again_also_after_a_restart() {
    let mut env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let first = json!({"node_id": root, "prompt": "one"});
    let first = Asked::new(&c, ID, "turn.send", first);
    drop(c);
    let mut c = env.client().await;
    c.ask("events.subscribe", json!({"project_id": pid})).await;
    let [_, reply] = turn_ids(is_new(&first.by(&mut c).await));
    ended(&mut c, reply).await;
    let second = json!({"node_id": reply, "prompt": "two"});
    let second = Asked::new(&c, ID - 7, "turn.send", second);

    env.restart().await;
    let mut c = env.client().await;
    is_new(&second.by(&mut c).await);
    let nodes = c.nodes(pid).await;
    assert_eq!((said(&nodes, "one"), said(&nodes, "two")), (1, 1));
}

#[tokio::test]
async fn what_was_carried_out_is_known_after_a_restart_and_after_a_crash() {
    let mut env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let never = json!({"name": "before the crash"});
    let never = Asked::new(&c, ID + 1, "collection.add", never);
    let mut crashed_before = env.as_after_a_crash();
    let send = json!({"node_id": root, "prompt": "hi"});
    let send = Asked::new(&c, ID, "turn.send", send);
    let turn = turn_ids(is_new(&send.by(&mut c).await));
    ended(&mut c, turn[1]).await;
    is_new(&never.by(&mut c).await);
    let mut crashed = env.as_after_a_crash();

    env.restart().await;
    crashed.start().await;
    for env in [&env, &crashed] {
        let mut c = env.client().await;
        assert_eq!(turn_ids(is_again(&send.by(&mut c).await)), turn);
        is_again(&never.by(&mut c).await);
        let nodes = c.nodes(pid).await;
        assert_eq!((said(&nodes, "hi"), replies(&nodes)), (1, 1));
    }
    crashed_before.start().await;
    is_new(&never.by(&mut crashed_before.client().await).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eight_at_once_with_one_id_make_one_message_and_all_get_its_answer() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    for (round, method) in ["turn.send", "message.post"].into_iter().enumerate() {
        let text = format!("at once by {method}");
        let params = match method {
            "turn.send" => json!({"node_id": root, "prompt": text}),
            _ => json!({"node_id": root, "text": text}),
        };
        let asked = Asked::new(&c, ID + round as u64, method, params);
        let gate = std::sync::Arc::new(tokio::sync::Barrier::new(8));
        let mut all = tokio::task::JoinSet::new();
        for _ in 0..8 {
            let (mut c, gate, line) = (env.client().await, gate.clone(), asked.line(false));
            all.spawn(async move {
                gate.wait().await;
                c.raw(&line).await
            });
        }
        let answers = all.join_all().await;
        assert_eq!(answers.iter().filter(|a| !a.again).count(), 1);
        let made = |a: &Response| match method {
            "turn.send" => result(a)["user_node"]["id"].clone(),
            _ => result(a)["id"].clone(),
        };
        assert!(answers.iter().all(|a| made(a) == made(&answers[0])));
        if method == "turn.send" {
            let [_, reply] = turn_ids(result(&answers[0]));
            ended(&mut c, reply).await;
            assert_eq!(said(&c.nodes(pid).await, &text), 1);
        } else {
            let posted = env.db().value::<i64>("SELECT count(*) FROM messages", ());
            assert_eq!(posted, 1);
        }
    }
}

#[tokio::test]
async fn a_queued_message_is_queued_once_and_sent_once() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let first = json!({"node_id": root, "prompt": "write"});
    let [_, reply] = turn_ids(&c.ask("turn.send", first).await);
    let asked = c.control_request().await;
    let post = json!({"node_id": root, "text": "and then this"});
    let post = Asked::new(&c, ID, "message.post", post);
    let posted = is_new(&post.by(&mut c).await)["id"].clone();
    let mut other = env.client().await;
    assert_eq!(is_again(&post.by(&mut other).await)["id"], posted);
    let waits = c.ask("message.inbox", json!({"node_id": root})).await;
    assert_eq!(waits["waiting"].as_array().unwrap().len(), 1);

    let no = json!({"request_id": asked.request_id, "decision": "deny"});
    let no = Asked::new(&c, ID + 1, "permission.respond", no);
    is_new(&no.by(&mut c).await);
    ended(&mut c, reply).await;
    let next = c.control_request().await.node_id;
    assert_ne!(next, reply);
    assert_eq!(is_again(&post.by(&mut other).await)["id"], posted);
    assert_eq!(said(&c.nodes(pid).await, "and then this"), 1);
}

#[tokio::test]
async fn a_saved_prompt_is_sent_once() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.turn(root, "hi").await;
    let saved = json!({"node_id": root, "text": "for later"});
    let saved = c.ask("inbox.save", saved).await["id"].clone();
    let send = json!({"saved_prompt_id": saved});
    let send = Asked::new(&c, ID, "inbox.send", send);
    let turn = turn_ids(is_new(&send.by(&mut c).await));
    ended(&mut c, turn[1]).await;
    assert_eq!(turn_ids(is_again(&send.by(&mut c).await)), turn);
    assert_eq!(said(&c.nodes(pid).await, "for later"), 1);
}

#[tokio::test]
async fn an_answer_to_a_permission_is_given_once_and_never_to_another_question() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let write = json!({"node_id": root, "prompt": "write"});
    c.ask("turn.send", write).await;
    let first = c.control_request().await;
    let no = json!({"request_id": first.request_id, "decision": "deny"});
    let no = Asked::new(&c, ID, "permission.respond", no);
    is_new(&no.by(&mut c).await);
    ended(&mut c, first.node_id).await;

    let more = json!({"node_id": first.node_id, "prompt": "write once more"});
    c.ask("turn.send", more).await;
    let second = c.control_request().await;
    assert_ne!(second.request_id, first.request_id);
    assert_eq!(is_again(&no.by(&mut c).await), &Value::Null);
    let open = c.ask("inbox.list", json!({})).await;
    assert_eq!(open["pending"][0]["request_id"], json!(second.request_id));

    let mut for_another = no.params.clone();
    for_another["request_id"] = json!(second.request_id);
    let for_another = Asked::new(&c, ID, "permission.respond", for_another);
    is_error(&for_another.by(&mut c).await, ErrorCode::UsedId, false);
    let open = c.ask("inbox.list", json!({})).await;
    assert_eq!(open["pending"][0]["request_id"], json!(second.request_id));
}

#[tokio::test]
async fn an_answer_that_comes_after_its_question_is_gone_is_refused_for_good() {
    let mut env = Env::new("deny").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let write = json!({"node_id": root, "prompt": "write"});
    c.ask("turn.send", write).await;
    let asked = c.control_request().await;
    let yes = json!({"request_id": asked.request_id, "decision": "allow"});
    let yes = Asked::new(&c, ID, "permission.respond", yes);
    env.restart().await;
    let mut c = env.client().await;
    is_error(&yes.by(&mut c).await, ErrorCode::NotFound, false);
    is_error(&yes.by(&mut c).await, ErrorCode::NotFound, true);
}

#[tokio::test]
async fn one_id_with_other_content_is_refused_and_changes_nothing() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let add = Asked::new(&c, ID, "collection.add", json!({"name": "Work"}));
    is_new(&add.by(&mut c).await);
    let before = env.db().all_rows();
    for (method, params) in [
        ("collection.add", json!({"name": "Home"})),
        ("turn.send", json!({"node_id": root, "prompt": "hi"})),
        ("collection.restore", json!({"collection_id": 2})),
    ] {
        let other = Asked::new(&c, ID, method, params);
        is_error(&other.by(&mut c).await, ErrorCode::UsedId, false);
        is_error(&other.dropped_by(&mut c).await, ErrorCode::UsedId, false);
    }
    assert_eq!(env.db().all_rows(), before);
    assert_eq!(said(&c.nodes(pid).await, "hi"), 0);
    is_again(&add.by(&mut c).await);
}

#[tokio::test]
async fn the_order_of_the_fields_does_not_make_another_request() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let since = stands_at(&c);
    let one = format!(
        r#"{{"id":5,"once":{{"since":{since}}},"method":"settings.set","params":{{"scope":"global","key":"k","value":{{"a":[1,{{"x":1,"y":2}}],"b":2}}}}}}"#
    );
    let other = format!(
        r#"{{"params":{{"value":{{"b":2,"a":[1,{{"y":2,"x":1}}]}},"key":"k","scope":"global"}},"method":"settings.set","once":{{"since":{since}}},"id":5}}"#
    );
    is_new(&c.raw(&format!("{one}\n")).await);
    is_again(&c.raw(&format!("{other}\n")).await);
}

#[tokio::test]
async fn what_was_refused_stays_refused_with_the_same_code_and_plain_words() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let secret = "a name that is taken";
    c.ask("collection.add", json!({"name": secret})).await;
    let add = Asked::new(&c, ID, "collection.add", json!({"name": secret}));
    is_error(&add.by(&mut c).await, ErrorCode::AlreadyExists, false);
    let list = c.ask("collection.list", json!({})).await;
    let taken = list.as_array().unwrap().last().unwrap()["id"].clone();
    c.ask("collection.delete", json!({"collection_id": taken}))
        .await;
    let again = add.by(&mut c).await;
    is_error(&again, ErrorCode::AlreadyExists, true);
    let Outcome::Error(e) = again.outcome else {
        unreachable!("it was refused");
    };
    assert_eq!((e.driver, e.path, e.full), (None, None, None));
    assert!(!e.message.contains(secret), "{}", e.message);
    let anew = Asked::new(&c, ID + 1, "collection.add", json!({"name": secret}));
    is_new(&anew.by(&mut c).await);
}

#[tokio::test]
async fn with_drop_it_is_only_looked_up_and_its_id_is_spent() {
    let mut env = Env::new("allow").await;
    let mut c = env.client().await;
    let done = Asked::new(&c, ID, "collection.add", json!({"name": "Work"}));
    is_new(&done.by(&mut c).await);
    let never = Asked::new(&c, ID + 1, "collection.add", json!({"name": "Home"}));
    for _ in 0..2 {
        assert_eq!(is_again(&done.dropped_by(&mut c).await)["name"], "Work");
        is_error(&never.dropped_by(&mut c).await, ErrorCode::Dropped, false);
        is_error(&never.by(&mut c).await, ErrorCode::Dropped, false);
        env.restart().await;
        c = env.client().await;
    }
    let names = c.ask("collection.list", json!({})).await;
    assert!(!names.to_string().contains("Home"), "{names}");
}

#[tokio::test]
async fn what_was_begun_and_not_ended_is_unsure_and_not_done_again() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let write = json!({"node_id": root, "prompt": "write"});
    c.ask("turn.send", write).await;
    let asked = c.control_request().await;
    let no = json!({"request_id": asked.request_id, "decision": "deny"});
    let no = Asked::new(&c, ID, "permission.respond", no);
    env.db().refuse("UPDATE ON requests");
    is_new(&no.by(&mut c).await);
    env.db().stop_refusing();
    ended(&mut c, asked.node_id).await;
    let mut crashed = env.as_after_a_crash();
    crashed.start().await;
    for env in [&env, &crashed] {
        let mut c = env.client().await;
        is_error(&no.by(&mut c).await, ErrorCode::Unsure, false);
        is_error(&no.dropped_by(&mut c).await, ErrorCode::Unsure, false);
    }
}

#[tokio::test]
async fn what_cannot_be_noted_as_begun_is_not_begun() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let write = json!({"node_id": root, "prompt": "write"});
    c.ask("turn.send", write).await;
    let asked = c.control_request().await;
    let no = json!({"request_id": asked.request_id, "decision": "deny"});
    let no = Asked::new(&c, ID, "permission.respond", no);
    env.db().refuse("INSERT ON requests");
    is_error(&no.by(&mut c).await, ErrorCode::Internal, false);
    let open = c.ask("inbox.list", json!({})).await;
    assert_eq!(open["pending"][0]["request_id"], json!(asked.request_id));
    env.db().stop_refusing();
    is_new(&no.by(&mut c).await);
    ended(&mut c, asked.node_id).await;
}

#[tokio::test]
async fn from_an_unknown_run_or_from_before_the_floor_it_is_unsure_and_not_noted() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let mut add = Asked::new(&c, ID, "collection.add", json!({"name": "Work"}));
    let (known, n) = (add.since.clone(), add.since["n"].as_u64().unwrap());
    let other = Asked::new(&c, ID + 1, "collection.add", json!({"name": "Home"}));
    is_new(&other.by(&mut c).await);
    let before = env.db().all_rows();
    add.since = json!({"run": "c41a000000000000000000000000009e", "n": n});
    is_error(&add.by(&mut c).await, ErrorCode::Unsure, false);
    is_error(&add.dropped_by(&mut c).await, ErrorCode::Unsure, false);
    assert_eq!(env.db().all_rows(), before);

    add.since = known;
    let floor = "INSERT OR REPLACE INTO settings (scope, key, value_json)
                 VALUES ('global', 'requests_floor', ?1)";
    env.db().change(floor, [n.to_string()]);
    is_error(&add.by(&mut c).await, ErrorCode::Unsure, false);
    env.db().change(floor, [(n - 1).to_string()]);
    is_new(&add.by(&mut c).await);
}

#[tokio::test]
async fn nobody_sets_what_the_daemon_keeps_about_requests() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let before = env.db().all_rows();
    for key in ["requests_floor", "requests_secret"] {
        let set = json!({"scope": "global", "key": key, "value": 7});
        let no = c.try_ask("settings.set", set).await.unwrap_err();
        assert_eq!(no.0, "bad_request", "{}", no.1);
    }
    assert_eq!(env.db().all_rows(), before);
}

#[tokio::test]
async fn no_word_of_a_user_is_in_what_is_kept_and_the_same_words_look_different_elsewhere() {
    let mut kept = vec![];
    for _ in 0..2 {
        let env = Env::new("allow").await;
        let mut c = env.client().await;
        let (_, root) = c.setup(&env.proj()).await;
        let note = json!({"node_id": root, "text": "marigold"});
        is_new(&Asked::new(&c, ID, "inbox.save", note).by(&mut c).await);
        let empty = json!({"node_id": root, "text": " ", "attachments":
            [{"kind": "file", "name": "marigold", "data": "marigold"}]});
        let no = Asked::new(&c, ID + 1, "inbox.save", empty).by(&mut c).await;
        is_error(&no, ErrorCode::BadRequest, false);
        let rows = env.db().all_rows().into_iter();
        let rows: Vec<String> = rows.filter(|row| row.starts_with("requests ")).collect();
        assert_eq!(rows.len(), 2, "{rows:?}");
        for row in &rows {
            assert!(!row.contains("marigold"), "{row}");
            assert!(row.contains("inbox.save"), "{row}");
        }
        let what = "SELECT what FROM requests WHERE id = ?1";
        let what: Vec<u8> = env.db().value(what, [ID as i64]);
        assert_eq!(what.len(), 32);
        kept.push(what);
    }
    assert_ne!(kept[0], kept[1]);
}

#[tokio::test]
async fn a_stop_that_comes_again_stops_no_other_reply() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let write = json!({"node_id": root, "prompt": "write"});
    c.ask("turn.send", write).await;
    let first = c.control_request().await.node_id;
    let stop = Asked::new(&c, ID, "turn.cancel", json!({"node_id": root}));
    is_new(&stop.by(&mut c).await);
    c.finished(first).await;
    let more = json!({"node_id": first, "prompt": "write"});
    c.ask("turn.send", more).await;
    let second = c.control_request().await;
    is_again(&stop.by(&mut c).await);
    is_again(&stop.dropped_by(&mut env.client().await).await);
    let late = Asked::new(&c, ID + 1, "turn.cancel", json!({"node_id": root}));
    is_error(&late.dropped_by(&mut c).await, ErrorCode::Dropped, false);
    let open = c.ask("inbox.list", json!({})).await;
    assert_eq!(open["pending"][0]["request_id"], json!(second.request_id));
    let no = json!({"request_id": second.request_id, "decision": "deny"});
    c.ask("permission.respond", no).await;
    ended(&mut c, second.node_id).await;
}

#[tokio::test]
async fn a_stop_right_behind_a_message_is_done_once_with_it_and_twice_it_stops_nothing_more() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let send = json!({"node_id": root, "prompt": "write"});
    let send = Asked::new(&c, ID, "turn.send", send);
    let stop = Asked::new(&c, ID + 1, "turn.cancel", json!({"node_id": root}));
    let lines = [send.line(false), stop.line(false), stop.line(false)].concat();
    let mut answers = vec![c.raw(&lines).await];
    while answers.len() < 3 {
        answers.push(c.raw("").await);
    }
    let [_, reply] = turn_ids(is_new(&answers[0]));
    is_new(&answers[1]);
    is_again(&answers[2]);
    c.wait_event(|e| {
        matches!(e, Event::NodeUpdated { node } if node.id == reply
            && node.status != clerse_protocol::NodeStatus::Streaming)
            || matches!(e, Event::Result { node_id, .. } if *node_id == reply)
    })
    .await;
    assert_eq!(c.nodes(pid).await.len(), 2);
}

#[tokio::test]
async fn the_same_request_twice_on_one_connection_holds_up_nothing_behind_it() {
    let env = Env::with_aside("model_haiku", "aside_A", "").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    c.turn(root, "hi").await;
    let describe = Asked::new(&c, ID, "chat.describe", json!({"node_id": root}));
    let list = json!({"id": 9, "method": "project.list", "params": {}});
    let lines = format!("{}{}{list}\n", describe.line(false), describe.line(false));
    c.wr.write_all(lines.as_bytes()).await.unwrap();
    let mut answers = vec![];
    while answers.len() < 3 {
        if let ServerMsg::Response(answer) = c.read().await {
            answers.push(answer);
        }
    }
    let list = answers.iter().position(|a| a.id == 9);
    assert_eq!(list, Some(0));
    let [first, second] = [is_new(&answers[1]), is_again(&answers[2])];
    assert_eq!(first, second);
}

struct Each {
    env: Env,
    c: Client,
    id: u64,
}

impl Each {
    async fn is_done_once(&mut self, method: &'static str, params: Value) -> Value {
        self.id += 1;
        let asked = Asked::new(&self.c, self.id, method, params);
        let db = self.env.db();
        let rows = || {
            let kept = |row: &String| {
                let apart = ["event", "sqlite_sequence ", "requests "];
                !apart.iter().any(|table| row.starts_with(table))
            };
            let all = self.env.db().all_rows();
            all.into_iter().filter(kept).collect::<Vec<_>>()
        };
        let before = rows();
        db.refuse(REFUSED_DONE);
        let failed = asked.by(&mut self.c).await;
        db.stop_refusing();
        is_error(&failed, ErrorCode::Internal, false);
        assert_eq!(rows(), before, "{method} without its note");

        let first = asked.by(&mut self.c).await;
        let first = is_new(&first).clone();
        let after = rows();
        assert_ne!(after, before, "{method}");
        let again = asked.by(&mut self.c).await;
        assert_eq!(is_again(&again), &first, "{method}");
        assert_eq!(rows(), after, "{method} a second time");
        first
    }
}

#[tokio::test]
async fn each_change_is_stored_with_its_note_or_not_at_all_and_its_answer_comes_again() {
    let env = Env::with_aside("allow", "aside_A", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "hi").await;
    let first = json!({"scope": "global", "key": "figures", "value": true});
    is_new(&Asked::new(&c, ID, "settings.set", first).by(&mut c).await);
    let mut all = Each { env, c, id: ID };
    let chat = json!({"node_id": root});

    let work = all
        .is_done_once("collection.add", json!({"name": "Work"}))
        .await["id"]
        .clone();
    let home = all
        .is_done_once("collection.add", json!({"name": "Home"}))
        .await["id"]
        .clone();
    let it = json!({"collection_id": work});
    all.is_done_once("collection.move", json!({"collection_id": home, "to": 1}))
        .await;
    let into = json!({"project_id": pid, "collection_id": work});
    all.is_done_once("project.update", into).await;
    let moved = all.is_done_once("collection.delete", it.clone()).await;
    assert_eq!(moved, json!([pid]));
    all.is_done_once("collection.restore", it).await;
    let folder = all.env.dir.path().join("more");
    std::fs::create_dir(&folder).unwrap();
    let more = all
        .is_done_once("project.add", json!({"path": folder}))
        .await["id"]
        .clone();
    all.is_done_once("project.create", json!({"name": "New"}))
        .await;
    let archived = json!({"updates": [{"project_id": more, "state": "archived"}]});
    all.is_done_once("project.update_many", archived).await;
    all.is_done_once("project.add", json!({"path": folder}))
        .await;

    let title = json!({"node_id": root, "by": "owner", "title": "a name"});
    all.is_done_once("chat.update", title).await;
    let pin = json!({"node_id": root, "pinned": true});
    all.is_done_once("canvas.pin", pin).await;
    for off in [true, false] {
        let off = json!({"node_id": root, "off_canvas": off});
        all.is_done_once("chat.canvas", off).await;
    }
    let words = json!({"node_id": reply, "display_text": "shorter"});
    all.is_done_once("reply.update", words).await;
    let layout = json!({"project_id": pid, "layout": {"selected": root}});
    all.is_done_once("canvas.set", layout).await;
    let mode = json!({"node_id": root, "mode": "bypass"});
    all.is_done_once("chat.set_mode", mode).await;
    let set = json!({"scope": "global", "key": "figures", "value": false});
    all.is_done_once("settings.set", set).await;

    let from = json!({"project_id": pid, "parent_id": reply});
    let branch = all.is_done_once("branch.create", from).await["id"].clone();
    let dock = json!({"node_id": branch, "docked": true});
    all.is_done_once("branch.dock", dock).await;
    let it = json!({"node_id": branch});
    all.is_done_once("node.delete", it.clone()).await;
    all.is_done_once("node.restore", it).await;

    let note = json!({"kind": "note", "title": "idea", "text": "try x"});
    let view = json!({"project_id": pid, "item": note});
    let view = all.is_done_once("view.create", view).await["id"].clone();
    let it = json!({"view_id": view});
    let title = json!({"view_id": view, "item": {"kind": "note", "title": "new"}});
    all.is_done_once("view.update", title).await;
    all.is_done_once("view.delete", it.clone()).await;
    all.is_done_once("view.restore", it).await;

    let save = json!({"node_id": root, "text": "later"});
    let one = all.is_done_once("inbox.save", save).await;
    let two = json!({"node_id": root, "text": "even later"});
    all.is_done_once("inbox.save", two).await;
    let it = json!({"saved_prompt_id": one["id"]});
    let text = json!({"saved_prompt_id": one["id"], "version": one["version"], "text": "now"});
    all.is_done_once("inbox.update", text).await;
    let down = json!({"saved_prompt_id": one["id"], "to": 1});
    all.is_done_once("inbox.move", down).await;
    all.is_done_once("inbox.delete", it.clone()).await;
    all.is_done_once("inbox.restore", it).await;

    let off = json!({"node_id": root, "on": false});
    all.is_done_once("message.receive", off).await;
    let when = json!({"kind": "hours", "hours": 5});
    let schedule = json!({"node_id": root, "text": "look", "when": when});
    let schedule = all.is_done_once("schedule.add", schedule).await["id"].clone();
    let other = json!({"schedule_id": schedule, "text": "look again", "when": when});
    all.is_done_once("schedule.change", other).await;
    all.is_done_once("schedule.delete", json!({"schedule_id": schedule}))
        .await;

    let repo = json!({"node_id": root, "path": folder.canonicalize().unwrap()});
    all.is_done_once("repo.add", repo.clone()).await;
    all.is_done_once("repo.remove", repo).await;
    let login = all.env.dir.path().join("login");
    std::fs::create_dir(&login).unwrap();
    let account = json!({"driver": "claude", "name": "Second", "config_dir": login});
    let account = all.is_done_once("account.add", account).await["id"].clone();
    let name = json!({"account_id": account, "name": "Third"});
    all.is_done_once("account.update", name).await;
    let db = all.env.db();
    db.allow_rule(pid, "claude", "Bash", "command");
    let rule = db.value::<i64>("SELECT max(id) FROM allow_rules", ());
    let rule = json!({"rule_id": rule});
    all.is_done_once("allow_rule.delete", rule.clone()).await;
    all.is_done_once("allow_rule.restore", rule).await;
    let no = json!({"project_id": pid, "answer": "no"});
    all.is_done_once("folder.answer", no).await;

    all.is_done_once("chat.clear", chat.clone()).await;
    let wiped = all.is_done_once("chat.wipe", chat).await;
    let wipe = json!({"wipe_id": wiped["wipe_id"]});
    all.is_done_once("chat.unwipe", wipe).await;
}

#[tokio::test]
async fn a_turn_is_stored_with_its_note_or_not_at_all() {
    let env = Env::with_aside("allow", "aside_A", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let hi = json!({"node_id": root, "prompt": "hi"});
    let hi = Asked::new(&c, ID, "turn.send", hi);
    let without_note = async |c: &mut Client, asked: &Asked| {
        let before = c.nodes(pid).await;
        env.db().refuse(REFUSED_DONE);
        let failed = asked.by(c).await;
        env.db().stop_refusing();
        is_error(&failed, ErrorCode::Internal, false);
        assert_eq!(c.nodes(pid).await, before, "{}", asked.method);
    };
    without_note(&mut c, &hi).await;
    let [_, reply] = turn_ids(is_new(&hi.by(&mut c).await));
    ended(&mut c, reply).await;
    let on = json!({"node_id": reply, "prompt": "go on"});
    let on = Asked::new(&c, ID + 1, "turn.send", on);
    let resend = json!({"node_id": root, "prompt": "hi there"});
    let resend = Asked::new(&c, ID + 2, "turn.resend", resend);
    for asked in [&on, &resend] {
        without_note(&mut c, asked).await;
        let turn = turn_ids(is_new(&asked.by(&mut c).await));
        ended(&mut c, turn[1]).await;
        assert_eq!(turn_ids(is_again(&asked.by(&mut c).await)), turn);
    }
    let back = Asked::new(&c, ID + 3, "turn.restore", json!({"node_id": root}));
    without_note(&mut c, &back).await;
    is_new(&back.by(&mut c).await);
    is_again(&back.by(&mut c).await);

    let ask = json!({"node_id": reply, "prompt": "what is 2+2?"});
    let ask = Asked::new(&c, ID + 4, "aside.ask", ask);
    env.db().refuse(REFUSED_DONE);
    is_error(&ask.by(&mut c).await, ErrorCode::Internal, false);
    env.db().stop_refusing();
    let asides = json!({"project_id": pid});
    assert_eq!(c.ask("aside.list", asides.clone()).await, json!([]));
    let aside = is_new(&ask.by(&mut c).await)["id"].as_i64().unwrap();
    c.aside_done(aside).await;
    assert_eq!(is_again(&ask.by(&mut c).await)["id"], json!(aside));
    assert_eq!(
        c.ask("aside.list", asides).await.as_array().unwrap().len(),
        1
    );
    let branch = json!({"aside_id": aside});
    let branch = Asked::new(&c, ID + 5, "aside.branch", branch);
    without_note(&mut c, &branch).await;
    let made = is_new(&branch.by(&mut c).await)["branch_node_id"].clone();
    assert_eq!(is_again(&branch.by(&mut c).await)["branch_node_id"], made);
    for (i, method) in [(6, "aside.delete"), (7, "aside.restore")] {
        let asked = Asked::new(&c, ID + i, method, json!({"aside_id": aside}));
        is_new(&asked.by(&mut c).await);
        is_again(&asked.by(&mut c).await);
    }
}

#[tokio::test]
async fn what_it_made_and_is_gone_since_comes_again_as_nothing() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, _) = c.setup(&env.proj()).await;
    let note = json!({"kind": "note", "title": "idea", "text": "try x"});
    let view = json!({"project_id": pid, "item": note});
    let view = Asked::new(&c, ID, "view.create", view);
    let id = is_new(&view.by(&mut c).await)["id"].clone();
    c.ask("view.delete", json!({"view_id": id})).await;
    assert_eq!(is_again(&view.by(&mut c).await), &Value::Null);
}

#[tokio::test]
async fn a_view_read_by_a_repeat_counts_as_read_on_this_connection() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, _) = c.setup(&env.proj()).await;
    let figure = |text: &str| json!({"kind": "figure", "title": "f", "text": text});
    let view = json!({"project_id": pid, "item": figure("one")});
    let view = Asked::new(&c, ID, "view.create", view);
    let id = is_new(&view.by(&mut c).await)["id"].clone();
    let two = json!({"view_id": id, "item": figure("two")});
    c.ask("view.update", two).await;
    let three = json!({"view_id": id, "item": figure("three")});
    let mut other = env.client().await;
    let unread = other.try_ask("view.update", three.clone()).await;
    assert_eq!(unread.unwrap_err().0, "conflict");
    assert_eq!(is_again(&view.by(&mut other).await)["item"]["text"], "two");
    other.ask("view.update", three).await;
}

#[tokio::test]
async fn a_stopped_inbox_goes_on_once_and_a_schedule_sends_once() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.start(root, "run").await.unwrap();
    let first = c.control_request().await.node_id;
    let post = json!({"node_id": root, "text": "next"});
    c.ask("message.post", post).await;
    let gone = json!({"node_id": root, "text": "never"});
    let gone = c.ask("message.post", gone).await["id"].clone();
    let gone = Asked::new(&c, ID, "message.delete", json!({"message_id": gone}));
    is_new(&gone.by(&mut c).await);
    is_again(&gone.by(&mut c).await);
    c.ask("turn.cancel", json!({"node_id": root})).await;
    c.finished(first).await;

    let on = Asked::new(&c, ID + 1, "message.go_on", json!({"node_id": root}));
    is_new(&on.by(&mut c).await);
    let second = c.control_request().await.node_id;
    c.ask("turn.cancel", json!({"node_id": root})).await;
    c.finished(second).await;
    let post = json!({"node_id": root, "text": "stays"});
    c.ask("message.post", post).await;
    let inbox = json!({"node_id": root});
    let paused = c.ask("message.inbox", inbox.clone()).await;
    is_again(&on.by(&mut c).await);
    assert_eq!(c.ask("message.inbox", inbox.clone()).await, paused);

    let when = json!({"kind": "hours", "hours": 5});
    let schedule = json!({"node_id": root, "text": "look", "when": when});
    let schedule = c.ask("schedule.add", schedule).await["id"].clone();
    let send = json!({"schedule_id": schedule});
    let send = Asked::new(&c, ID + 2, "schedule.send", send);
    let sent = is_new(&send.by(&mut c).await)["id"].clone();
    let waits = c.ask("message.inbox", inbox.clone()).await;
    assert_eq!(is_again(&send.by(&mut c).await)["id"], sent);
    assert_eq!(c.ask("message.inbox", inbox).await, waits);
    assert_eq!(said(&c.nodes(pid).await, "never"), 0);
}

#[tokio::test]
async fn a_wipe_goes_on_when_its_connection_is_gone_and_is_done_once() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    c.turn(root, "hi").await;
    let gone = env.client().await;
    let wipe = Asked::new(&gone, ID, "chat.wipe", json!({"node_id": root}));
    wipe.and_hangs_up(gone).await;
    c.wait_event(|e| matches!(e, Event::ChatWiped { .. })).await;
    let again = wipe.by(&mut env.client().await).await;
    let all = c.ask("wipe.list", json!({})).await;
    assert_eq!(all.as_array().unwrap().len(), 1, "{all}");
    assert!(is_again(&again)["wipe_id"].is_i64(), "{again:?}");
}

#[tokio::test]
async fn nothing_is_noted_for_who_has_not_shown_the_key() {
    let env = Env::new("allow").await;
    let c = env.client().await;
    let add = Asked::new(&c, ID, "collection.add", json!({"name": "Work"}));
    let before = env.db().all_rows();
    let mut stranger = env.stranger().await;
    is_error(&add.by(&mut stranger).await, ErrorCode::NotAllowed, false);
    assert_eq!(env.db().all_rows(), before);
    is_new(&add.by(&mut env.client().await).await);
}

#[tokio::test]
async fn what_names_nothing_is_refused_with_the_same_code_twice() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    c.setup(&env.proj()).await;
    let node = json!({"node_id": 999});
    let when = json!({"kind": "hours", "hours": 5});
    let all = [
        ("allow_rule.delete", json!({"rule_id": 999})),
        ("allow_rule.restore", json!({"rule_id": 999})),
        ("aside.delete", json!({"aside_id": 999})),
        ("aside.restore", json!({"aside_id": 999})),
        ("branch.dock", json!({"node_id": 999, "docked": true})),
        ("canvas.pin", json!({"node_id": 999, "pinned": true})),
        ("chat.clear", node.clone()),
        ("chat.unwipe", json!({"wipe_id": 999})),
        ("chat.wipe", node.clone()),
        ("collection.delete", json!({"collection_id": 999})),
        ("collection.restore", json!({"collection_id": 999})),
        ("inbox.delete", json!({"saved_prompt_id": 999})),
        ("inbox.restore", json!({"saved_prompt_id": 999})),
        ("message.delete", json!({"message_id": 999})),
        ("message.go_on", node.clone()),
        ("node.delete", node.clone()),
        ("node.restore", node.clone()),
        ("repo.remove", json!({"node_id": 999, "path": env.proj()})),
        (
            "schedule.change",
            json!({"schedule_id": 999, "text": "x", "when": when}),
        ),
        ("schedule.delete", json!({"schedule_id": 999})),
        ("schedule.send", json!({"schedule_id": 999})),
        ("shell.stop", json!({"shell_id": 999})),
        ("turn.cancel", node.clone()),
        ("turn.restore", node),
        ("view.delete", json!({"view_id": 999})),
        ("view.restore", json!({"view_id": 999})),
    ];
    for (id, (method, params)) in (ID..).zip(all) {
        let asked = Asked::new(&c, id, method, params);
        is_error(&asked.by(&mut c).await, ErrorCode::NotFound, false);
        is_error(&asked.by(&mut c).await, ErrorCode::NotFound, true);
    }
}
