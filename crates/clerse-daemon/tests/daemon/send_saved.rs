use crate::agy_chats::{self, agy_bin};
use crate::codex_chats::{SAYS_PINEAPPLE, START, codex_bin, script};
use crate::folder::add_hook;
use crate::harness::*;
use crate::saved_prompts::{heard, save, saved, texts, was_heard};
use clerse_protocol::{Event, Node, NodeStatus, Role};
use serde_json::{Value, json};

fn which(prompt: &Value) -> Value {
    json!({"saved_prompt_id": prompt["id"]})
}

fn with(prompt: &Value, more: Value) -> Value {
    let mut params = which(prompt);
    let more = more.as_object().unwrap().clone();
    params.as_object_mut().unwrap().extend(more);
    params
}

async fn send(c: &mut Client, prompt: &Value) -> [Node; 2] {
    let started = c.ask("inbox.send", which(prompt)).await;
    let nodes = ["user_node", "assistant_node"].map(|n| started[n].clone());
    let nodes = nodes.map(|n| serde_json::from_value::<Node>(n).unwrap());
    c.finished(nodes[1].id).await;
    nodes
}

async fn messages(c: &mut Client, pid: i64) -> Vec<Node> {
    let mut nodes = c.nodes(pid).await;
    nodes.retain(|n| n.role == Role::User && n.status == NodeStatus::Done);
    nodes
}

async fn is_sent_by(env: &mut Env, log: &str, picks: Value) {
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let mut other = env.client().await;
    let file = json!({"kind": "file", "name": "a.rs", "data": "fn plum() {}"});
    let note = json!({"kind": "note", "name": "n", "data": "a quince"});
    let params = json!({"node_id": root, "text": " which fruit?\n", "attachments": [file, note]});
    let prompt = c.ask("inbox.save", params).await;
    let stays = save(&mut c, root, "stays").await;
    other.call("project.list", json!({})).await;
    other.events.clear();

    let sent = c.ask("inbox.send", with(&prompt, picks.clone())).await;
    let reply = sent["assistant_node"]["id"].as_i64().unwrap();
    c.finished(reply).await;
    let left = heard(&mut other).await;
    assert_eq!(texts(left["prompts"].as_array().unwrap()), ["stays"]);
    let gone = c.try_ask("inbox.restore", which(&prompt)).await;
    assert_eq!(gone.unwrap_err().0, "not_found", "it is a message now");

    env.restart().await;
    let mut c = env.client().await;
    let left = saved(&mut c, pid).await;
    assert_eq!(
        (&left[0]["id"], &left[0]["position"]),
        (&stays["id"], &json!(0))
    );
    assert_eq!(left.len(), 1);
    let nodes = c.nodes(pid).await;
    let answer = nodes.iter().find(|n| n.id == reply).unwrap();
    assert_eq!(
        answer.status,
        NodeStatus::Done,
        "{:?}",
        answer.content.error
    );
    let [message] = &messages(&mut c, pid).await[..] else {
        panic!("one message");
    };
    assert_eq!(answer.parent_id, Some(message.id));
    assert_eq!(message.content.text, " which fruit?\n");
    assert_eq!(message.account_id, picks["account_id"].as_i64().unwrap());
    assert_eq!(message.content.model.as_deref(), picks["model"].as_str());
    assert_eq!(message.content.effort.as_deref(), picks["effort"].as_str());
    assert_eq!(message.content.attachments.len(), 2);
    for (stored, given) in message.content.attachments.iter().zip([file, note]) {
        let got = c.call("attachment.get", json!({"id": stored.id})).await;
        assert_eq!(
            (&got["name"], &got["data"]),
            (&given["name"], &given["data"])
        );
    }
    let log = std::fs::read_to_string(env.dir.path().join(log)).unwrap();
    for told in ["which fruit?", "fn plum() {}", "a quince"] {
        assert!(log.contains(told), "{told}: {log}");
    }
}

#[tokio::test]
async fn a_saved_prompt_is_sent_with_its_attachments_and_leaves_the_list_with_claude() {
    let mut env = Env::new("allow").await;
    let picks = json!({"account_id": 1, "model": "opus", "effort": "low"});
    is_sent_by(&mut env, "fake.log", picks).await;
}

#[tokio::test]
async fn a_saved_prompt_is_sent_with_its_attachments_and_leaves_the_list_with_codex() {
    let mut env = Env::new("allow").await;
    let bin = codex_bin(&env, &script(&[START, SAYS_PINEAPPLE]), "");
    let account = json!({"driver": "codex", "name": "Codex", "bin": bin});
    let account = env.client().await.call("account.add", account).await["id"].clone();
    is_sent_by(&mut env, "codex.log", json!({"account_id": account})).await;
}

#[tokio::test]
async fn a_saved_prompt_is_sent_with_its_attachments_and_leaves_the_list_with_antigravity() {
    let mut env = Env::new("allow").await;
    let mut lines = agy_chats::start();
    lines.extend(agy_chats::turn(agy_chats::ONE, 3, "PINEAPPLE"));
    env.agy_bin = Some(agy_bin(&env, &lines, ""));
    env.restart().await;
    let accounts = env.client().await.call("account.list", json!({})).await;
    let mut accounts = accounts.as_array().unwrap().iter();
    let agy = accounts.find(|a| a["driver"] == "antigravity").unwrap();
    is_sent_by(&mut env, "agy.log", json!({"account_id": agy["id"]})).await;
}

#[tokio::test]
async fn a_busy_chat_refuses_a_saved_prompt_and_keeps_it_in_the_list() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let prompt = save(&mut c, root, "later").await;
    let running = c.start(root, "run").await.unwrap();
    let request = c.control_request().await;
    c.events.clear();

    let busy = c.try_ask("inbox.send", which(&prompt)).await;
    let reply = &running["assistant_node"]["id"];
    let same = c.start(reply.as_i64().unwrap(), "later").await;
    assert_eq!(busy.as_ref().unwrap_err().0, "busy");
    assert_eq!(busy, same, "as turn.send says it");
    assert_eq!(saved(&mut c, pid).await, std::slice::from_ref(&prompt));
    assert!(!was_heard(&c), "{:?}", c.events);
    assert_eq!(messages(&mut c, pid).await.len(), 1);

    let deny = json!({"request_id": request.request_id, "decision": "deny"});
    c.call("permission.respond", deny).await;
    c.finished(reply.as_i64().unwrap()).await;
    c.parked().await;
    let sent = c.ask("inbox.send", which(&prompt)).await;
    assert_eq!(&sent["user_node"]["parent_id"], reply);
    assert_eq!(saved(&mut c, pid).await, [] as [Value; 0]);
}

#[tokio::test]
async fn a_saved_prompt_that_turn_send_would_refuse_stays_in_the_list() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let prompt = save(&mut c, root, "later").await;
    let refused = [
        (json!({"model": "--model"}), "bad_request"),
        (json!({"effort": "very high"}), "bad_request"),
        (json!({"account_id": 99}), "not_found"),
        (json!({}), "folder_question"),
    ];
    for (picks, code) in refused {
        if code == "folder_question" {
            add_hook(&env.proj());
        }
        let as_message = {
            let mut params = json!({"node_id": root, "prompt": "later"});
            let picks = picks.as_object().unwrap().clone();
            params.as_object_mut().unwrap().extend(picks);
            params
        };
        let no = c.try_ask("inbox.send", with(&prompt, picks)).await;
        assert_eq!(no.as_ref().unwrap_err().0, code);
        assert_eq!(no, c.try_ask("turn.send", as_message).await);
        assert_eq!(saved(&mut c, pid).await, std::slice::from_ref(&prompt));
    }
    assert_eq!(messages(&mut c, pid).await, []);
    let unknown = c.try_ask("inbox.send", json!({"saved_prompt_id": 99}));
    assert_eq!(unknown.await.unwrap_err().0, "not_found");
}

#[tokio::test]
async fn sends_of_one_saved_prompt_at_once_give_one_message() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let mut tip = root;
    let mut clients = vec![];
    for _ in 0..4 {
        clients.push(env.client().await);
    }
    for round in 1..=5 {
        let prompt = save(&mut c, tip, "once").await;
        let sends = clients.into_iter().map(|mut client| {
            let params = which(&prompt);
            tokio::spawn(async move {
                let sent = client.try_ask("inbox.send", params).await;
                (client, sent)
            })
        });
        let sends: Vec<_> = sends.collect();
        clients = vec![];
        let mut started = vec![];
        for send in sends {
            let (client, sent) = send.await.unwrap();
            clients.push(client);
            match sent {
                Ok(sent) => started.push(sent["assistant_node"]["id"].as_i64().unwrap()),
                Err((code, _)) => {
                    assert!(["busy", "went_on", "not_found"].contains(&&*code), "{code}");
                }
            }
        }
        assert_eq!(started.len(), 1);
        tip = started[0];
        c.finished(tip).await;
        c.parked().await;
        assert_eq!(messages(&mut c, pid).await.len(), round);
        assert_eq!(saved(&mut c, pid).await, [] as [Value; 0]);
    }
}

#[tokio::test]
async fn a_saved_prompt_is_the_next_message_of_its_own_line() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let first = c.turn(root, "first").await;
    let at = json!({"project_id": pid, "parent_id": first});
    let head = c.call("branch.create", at).await["id"].as_i64().unwrap();
    let in_branch = [
        save(&mut c, head, "fills the branch").await,
        save(&mut c, head, "goes on there").await,
    ];
    let in_chat = [
        save(&mut c, root, "goes on in the chat").await,
        save(&mut c, first, "after a retry").await,
        save(&mut c, first, "after a clear").await,
    ];

    let [message, reply] = send(&mut c, &in_branch[0]).await;
    assert_eq!(message.id, head, "its draft is filled");
    let [message, _] = send(&mut c, &in_branch[1]).await;
    assert_eq!(message.parent_id, Some(reply.id));

    let [message, _] = send(&mut c, &in_chat[0]).await;
    assert_eq!(message.parent_id, Some(first));
    assert!(!message.content.branch_head);
    let (again, reply) = c.resent(json!({"node_id": message.id})).await;
    assert_ne!(again, message.id);
    let [message, reply] = {
        let sent = send(&mut c, &in_chat[1]).await;
        assert_eq!(sent[0].parent_id, Some(reply));
        sent
    };
    assert_eq!(message.content.session_epoch, 0);
    c.parked().await;
    c.call("chat.clear", json!({"node_id": reply.id})).await;
    let [message, _] = send(&mut c, &in_chat[2]).await;
    assert_eq!(message.parent_id, Some(reply.id));
    assert_eq!(message.content.session_epoch, 1);
}

#[tokio::test]
async fn a_send_that_cannot_be_stored_leaves_the_prompt_and_no_message() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let params = json!({"node_id": root, "text": "kept",
        "attachments": [{"kind": "file", "name": "f", "data": "of it"}]});
    let prompt = c.ask("inbox.save", params).await;
    let db = rusqlite::Connection::open(env.dir.path().join("data/clerse.db")).unwrap();
    let failing_steps = [
        "INSERT ON nodes",
        "INSERT ON attachments",
        "DELETE ON attachments",
        "DELETE ON saved_prompts",
    ];
    for chat_has_messages in [false, true] {
        if chat_has_messages {
            c.turn(root, "first").await;
            c.parked().await;
        }
        let nodes = c.nodes(pid).await;
        forget_events(&mut c).await;
        for step in failing_steps {
            let fails = format!(
                "CREATE TRIGGER fails BEFORE {step} BEGIN SELECT RAISE(ABORT, 'no room'); END"
            );
            db.execute_batch(&fails).unwrap();
            let failed = c.try_ask("inbox.send", which(&prompt)).await;
            assert_eq!(failed.unwrap_err().0, "internal", "{step}");
            db.execute_batch("DROP TRIGGER fails").unwrap();
            assert_eq!(
                saved(&mut c, pid).await,
                std::slice::from_ref(&prompt),
                "{step}"
            );
            assert_eq!(c.nodes(pid).await, nodes, "{step}");
            let file = json!({"id": prompt["attachments"][0]["id"]});
            assert_eq!(c.call("attachment.get", file).await["data"], "of it");
        }
        assert!(!was_heard(&c), "{:?}", c.events);
    }
    let [message, _] = send(&mut c, &prompt).await;
    assert_eq!(message.content.text, "kept");
    assert_eq!(saved(&mut c, pid).await, [] as [Value; 0]);
}

async fn forget_events(c: &mut Client) {
    c.call("project.list", json!({})).await;
    c.events.clear();
}

#[tokio::test]
async fn a_saved_prompt_that_could_not_be_stored_leaves_the_chat_in_bypass() {
    let env = Env::new("allow").await;
    let bin = codex_bin(&env, &script(&[START, SAYS_PINEAPPLE]), "");
    let mut c = env.client().await;
    let account = json!({"driver": "codex", "name": "Codex", "bin": bin});
    let codex = c.call("account.add", account).await["id"].clone();
    let (_, root) = c.setup(&env.proj()).await;
    c.turn(root, "first").await;
    c.parked().await;
    let bypass = json!({"node_id": root, "mode": "bypass"});
    let bypass = c.call("chat.set_mode", bypass).await;
    let prompt = save(&mut c, root, "later").await;
    let to_codex = with(&prompt, json!({"account_id": codex}));
    forget_events(&mut c).await;

    let db = rusqlite::Connection::open(env.dir.path().join("data/clerse.db")).unwrap();
    db.execute_batch(
        "CREATE TRIGGER fails BEFORE INSERT ON nodes BEGIN SELECT RAISE(ABORT, 'no room'); END",
    )
    .unwrap();
    let failed = c.try_ask("inbox.send", to_codex.clone()).await;
    assert_eq!(failed.unwrap_err().0, "internal");
    let mode = json!({"node_id": root});
    assert_eq!(c.call("chat.get_mode", mode.clone()).await, bypass);
    let told = |e: &Event| matches!(e, Event::ChatModeUpdated { .. });
    assert!(!c.events.iter().any(told), "{:?}", c.events);

    db.execute_batch("DROP TRIGGER fails").unwrap();
    c.ask("inbox.send", to_codex).await;
    assert_eq!(c.call("chat.get_mode", mode).await["mode"], "auto");
    c.wait_event(told).await;
}
