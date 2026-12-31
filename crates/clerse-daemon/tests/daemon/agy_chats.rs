//! Antigravity chats end to end: real socket, real SQLite, `clerse-fake-acp` playing the recorded
//! start of `agy acp`, its one recorded turn, and turns made after the protocol.

use crate::codex_chats::{self, codex_bin};
use crate::harness::*;
use crate::messages::inbox;
use crate::repos::{folders, named};
use crate::spawned::{Mcp, agents, ended};
use clerse_protocol::{
    Account, AgentStatus, Allow, Driver, EndReason, Event, FileChange, Node, NodeStatus,
    PermissionMode, PermissionOutcome, ToolKind,
};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::time::timeout;

pub(crate) const ONE: &str = "00000000-0000-0000-0000-000000000628";

fn send(msg: Value) -> Value {
    json!({ "dir": "send", "msg": msg })
}

fn recv(msg: Value) -> Value {
    json!({ "dir": "recv", "msg": msg })
}

pub(crate) fn start() -> Vec<Value> {
    recorded("startup")
}

fn recorded(name: &str) -> Vec<Value> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../dev/fixtures/agy/");
    let text = std::fs::read_to_string(format!("{path}{name}.jsonl")).unwrap();
    text.lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn opened() -> Value {
    let mut all = start().into_iter().map(|mut e| e["msg"].take());
    let is_reply = |m: &Value| m["result"]["sessionId"] == ONE;
    all.find(is_reply).unwrap()["result"].take()
}

fn opens(method: &str, session: &str) -> Vec<Value> {
    let mut reply = opened();
    reply["sessionId"] = json!(session);
    vec![
        send(json!({ "id": 50, "method": method, "params": { "sessionId": session } })),
        recv(json!({ "id": 50, "result": reply })),
    ]
}

pub(crate) fn update(session: &str, update: Value) -> Value {
    let params = json!({ "sessionId": session, "update": update });
    recv(json!({ "method": "session/update", "params": params }))
}

fn text(session: &str, text: &str) -> Value {
    let content = json!({ "type": "text", "text": text });
    let said =
        json!({ "sessionUpdate": "agent_message_chunk", "messageId": "m", "content": content });
    update(session, said)
}

pub(crate) fn prompt(session: &str, id: i64) -> Value {
    send(json!({ "id": id, "method": "session/prompt", "params": { "sessionId": session } }))
}

pub(crate) fn ends(id: i64, reason: &str) -> Value {
    let usage = json!({ "inputTokens": 9, "outputTokens": 1, "totalTokens": 10 });
    recv(json!({ "id": id, "result": { "stopReason": reason, "usage": usage } }))
}

pub(crate) fn turn(session: &str, id: i64, said: &str) -> Vec<Value> {
    vec![
        prompt(session, id),
        text(session, said),
        ends(id, "end_turn"),
    ]
}

fn asks(id: i64) -> Vec<Value> {
    let tool = json!({ "toolCallId": "t", "title": "Clean up", "kind": "execute",
        "rawInput": { "CommandLine": "rm build", "Cwd": "/etc" } });
    let options = json!([
        { "optionId": "once", "name": "Allow once", "kind": "allow_once" },
        { "optionId": "always", "name": "Always allow", "kind": "allow_always" },
        { "optionId": "no", "name": "Reject", "kind": "reject_once" },
    ]);
    let ask = json!({ "sessionId": ONE, "toolCall": tool, "options": options });
    vec![
        prompt(ONE, id),
        recv(json!({ "id": 90, "method": "session/request_permission", "params": ask })),
    ]
}

fn chooses(option: &str) -> Value {
    let outcome = json!({ "outcome": "selected", "optionId": option });
    send(json!({ "id": 90, "result": { "outcome": outcome } }))
}

pub(crate) fn agy_bin(env: &Env, script: &[Value], extra: &str) -> PathBuf {
    let dir = env.dir.path();
    let lines: String = script.iter().map(|e| format!("{e}\n")).collect();
    std::fs::write(dir.join("agy.jsonl"), lines).unwrap();
    let bin = dir.join("agy.sh");
    let text = format!(
        "#!/bin/sh\nFAKE_ACP_LOG='{0}/agy.log' FAKE_ACP_FIXTURE='{0}/agy.jsonl' {extra} exec '{1}' \"$@\"\n",
        dir.display(),
        env!("CARGO_BIN_EXE_clerse-fake-acp"),
    );
    std::fs::write(&bin, text).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    bin
}

struct Chat {
    env: Env,
    c: Client,
    account: i64,
    project: i64,
    root: i64,
}

async fn chat(script: &[Value]) -> Chat {
    chat_with(script, "").await
}

async fn chat_with(script: &[Value], extra: &str) -> Chat {
    let mut env = Env::new("allow").await;
    env.agy_bin = Some(agy_bin(&env, script, extra));
    env.restart().await;
    let mut c = env.client().await;
    let (project, root) = c.setup(&env.proj()).await;
    let mut chat = Chat {
        env,
        c,
        account: 0,
        project,
        root,
    };
    let found = chat.agy().await;
    assert_eq!(
        (found.driver, &found.name[..]),
        (Driver::Antigravity, "Antigravity")
    );
    chat.account = found.id;
    chat
}

impl Chat {
    fn log(&self) -> String {
        std::fs::read_to_string(self.env.dir.path().join("agy.log")).unwrap_or_default()
    }

    fn heard(&self) -> Vec<Value> {
        (self.log().lines())
            .filter_map(|l| serde_json::from_str(l.strip_prefix("stdin ")?).ok())
            .collect()
    }

    fn sent(&self, method: &str) -> Vec<Value> {
        let all = self.heard().into_iter().filter(|m| m["method"] == method);
        all.map(|mut m| m["params"].take()).collect()
    }

    fn opened(&self, method: &str) -> Vec<Value> {
        let mut all = self.sent(method);
        for params in &mut all {
            let servers = params["mcpServers"].as_array().unwrap();
            params["mcpServers"] = servers.iter().map(|s| s["name"].clone()).collect();
        }
        all
    }

    async fn answer(&mut self, request_id: String, decision: &str) {
        let answer = json!({ "request_id": request_id, "decision": decision });
        self.c.call("permission.respond", answer).await;
    }

    fn prompts(&self) -> Vec<String> {
        let is_of_the_app = |text: &str| text.contains("Not from the user, but from the app");
        let of_the_user = |mut texts: Vec<String>| {
            texts.retain(|text| !is_of_the_app(text));
            assert_eq!(texts.len(), 1, "{texts:?}");
            texts.remove(0)
        };
        self.blocks().into_iter().map(of_the_user).collect()
    }

    fn blocks(&self) -> Vec<Vec<String>> {
        let text = |block: &Value| block["text"].as_str().unwrap().to_owned();
        let texts = |p: &Value| p["prompt"].as_array().unwrap().iter().map(text).collect();
        self.sent("session/prompt").iter().map(texts).collect()
    }

    fn home(&self) -> PathBuf {
        self.env.clerse_home().join("proj")
    }

    fn where_rules_go(&self) -> String {
        let home = self.home();
        let home = home.display();
        format!(
            "<attachment kind=\"note\" name=\"Not from the user, but from the app: where new rules \
             go\">\nThis project's own files (CLAUDE.md, .claude, notes, rules) live in {home}, never \
             in the repository: write lasting rules to {home}/CLAUDE.md.\n</attachment>"
        )
    }

    async fn moves(&mut self, node: i64, from: &Path, to: &Path) {
        self.c.ask("repo.add", named(node, to)).await;
        self.c.ask("repo.remove", named(node, from)).await;
    }

    async fn has_done(&mut self, id: i64) -> Node {
        let node = self.reply(id).await;
        assert_eq!(node.status, NodeStatus::Done, "{:?}", node.content.error);
        node
    }

    async fn agy(&mut self) -> Account {
        let all = self.c.call("account.list", json!({})).await;
        let all: Vec<Account> = serde_json::from_value(all).unwrap();
        let mut agy = all.into_iter().filter(|a| a.driver == Driver::Antigravity);
        agy.next().expect("an account for the agy that was found")
    }

    async fn start(&mut self) -> i64 {
        self.says(self.root, self.account, "hi").await
    }

    async fn says(&mut self, node: i64, account: i64, prompt: &str) -> i64 {
        let send = json!({ "node_id": node, "prompt": prompt, "account_id": account });
        let started = self.c.call("turn.send", send).await;
        started["assistant_node"]["id"].as_i64().unwrap()
    }

    async fn node(&mut self, id: i64) -> Node {
        let nodes = self.c.nodes(self.project).await;
        nodes.into_iter().find(|n| n.id == id).unwrap()
    }

    async fn reply(&mut self, id: i64) -> Node {
        self.c.finished(id).await;
        self.node(id).await
    }

    async fn restart(&mut self) {
        self.env.restart().await;
        self.c = self.env.client().await;
        let project = json!({ "project_id": self.project });
        self.c.call("events.subscribe", project).await;
    }
}

impl Chat {
    async fn says_as_recorded(&mut self, node: i64, prompt: &str) -> i64 {
        let send = json!({ "node_id": node, "prompt": prompt, "account_id": self.account,
            "model": "gemini-4-hydrogen", "effort": "low" });
        let started = self.c.call("turn.send", send).await;
        started["assistant_node"]["id"].as_i64().unwrap()
    }
}

#[tokio::test]
async fn a_real_turn_is_stored_as_it_was() {
    let mut chat = chat(&recorded("turn")).await;
    let id = chat.says_as_recorded(chat.root, "Do these steps").await;
    let node = chat.reply(id).await;
    let c = &node.content;
    assert_eq!(node.status, NodeStatus::Done, "{:?}", c.error);
    assert!(
        c.text.starts_with(
            "Created [fruit.txt](file:///tmp/clerse-fixture/proj/fruit.txt), verified"
        )
    );
    assert!(c.text.ends_with("read-only file system."));
    assert_eq!(c.model.as_deref(), Some("gemini-4-hydrogen"));
    let usage = c.usage.as_ref().unwrap();
    assert_eq!(
        (usage.output_tokens, usage.cache_read_input_tokens),
        (432, 27398)
    );

    let [write, cat, touch] = &c.tools[..] else {
        panic!("{:?}", c.tools);
    };
    let file = "/tmp/clerse-fixture/proj/fruit.txt";
    assert_eq!(write.kind, ToolKind::Edit);
    assert_eq!(
        write.input["file_path"], file,
        "not only agy's title: {}",
        write.name
    );
    assert_eq!(
        (&write.files[0].path[..], write.files[0].change),
        (file, FileChange::Added)
    );
    assert_eq!(write.files[0].hunks[0].lines, ["+PINEAPPLE"]);
    assert_eq!(
        (cat.kind, &cat.input["command"]),
        (ToolKind::Command, &json!("cat fruit.txt"))
    );
    assert!(cat.result.as_ref().unwrap().contains("PINEAPPLE"));
    assert!(touch.result.as_ref().unwrap().starts_with("exit code 1\n"));
    assert!(
        [write, cat, touch]
            .iter()
            .all(|t| t.permission.is_none() && !t.is_error)
    );
    let set: Vec<_> = (chat.sent("session/set_config_option").iter())
        .map(|p| p["configId"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        set,
        ["mode", "model", "thought_level", "mode"],
        "as recorded"
    );
}

#[tokio::test]
async fn a_turn_that_no_model_answered_failed_in_agys_words_and_can_be_retried() {
    const TWO: &str = "00000000-0000-0000-0000-000000000002";
    let mut chat = chat(&recorded("turn")).await;
    let first = chat.says_as_recorded(chat.root, "Do these steps").await;
    chat.reply(first).await;
    let mut script = recorded("quota");
    let mut reply = opened();
    reply["sessionId"] = json!(TWO);
    let mut new = send_new();
    new["msg"]["id"] = json!(50);
    script.extend([new, recv(json!({ "id": 50, "result": reply }))]);
    script.extend(turn(TWO, 51, "PINEAPPLE"));
    agy_bin(&chat.env, &script, "");
    chat.restart().await;

    let id = chat.says_as_recorded(first, "Which fruit?").await;
    let node = chat.reply(id).await;
    let c = &node.content;
    assert_eq!(
        (node.status, c.end),
        (NodeStatus::Error, Some(EndReason::RateLimited))
    );
    let why = c.error.as_deref().unwrap();
    assert!(
        why.starts_with("\u{26a0} Individual quota reached."),
        "{why:?}"
    );
    assert_eq!(c.text, "", "the words stand once, and are no answer");
    assert_eq!(c.usage, None);

    let again = json!({ "node_id": node.parent_id });
    let again = chat.c.call("turn.resend", again).await;
    let again = chat
        .reply(again["assistant_node"]["id"].as_i64().unwrap())
        .await;
    assert_eq!(again.content.text, "PINEAPPLE", "{:?}", again.content.error);
    assert!(
        chat.prompts().last().unwrap().contains("Do these steps"),
        "with the history"
    );
}

#[tokio::test]
async fn an_end_without_tokens_is_an_error_unless_a_command_was_sent_or_something_was_done() {
    let done = || recv(json!({ "id": 3, "result": { "stopReason": "end_turn" } }));
    let says = || text(ONE, "Weekly limit: 1 % left");
    let thought = json!({ "sessionUpdate": "agent_thought_chunk", "content": { "type": "text", "text": "Hm" } });
    let tokens = json!({ "inputTokens": 9, "outputTokens": 1, "totalTokens": 10 });
    let counted = json!({ "sessionUpdate": "usage_update", "used": 10, "size": 100,
        "_meta": { "antigravity": { "turnUsage": tokens } } });
    let full = json!({ "sessionUpdate": "usage_update", "used": 10, "size": 100 });
    for (sent, before, status) in [
        ("hi", vec![], NodeStatus::Error),
        ("hi", vec![update(ONE, full)], NodeStatus::Error),
        ("hi", vec![update(ONE, thought)], NodeStatus::Done),
        ("hi", vec![update(ONE, counted)], NodeStatus::Done),
        ("/usage", vec![], NodeStatus::Done),
    ] {
        let script = [
            start(),
            vec![prompt(ONE, 3)],
            before.clone(),
            vec![says(), done()],
        ]
        .concat();
        let mut chat = chat(&script).await;
        let id = chat.says(chat.root, chat.account, sent).await;
        let node = chat.reply(id).await;
        assert_eq!(node.status, status, "{sent} {before:?}");
        let shown = node.content.error.unwrap_or(node.content.text);
        assert_eq!(shown, "Weekly limit: 1 % left");
    }
    let mut chat = chat(&[start(), vec![prompt(ONE, 3), done()]].concat()).await;
    let id = chat.start().await;
    let why = chat.reply(id).await.content.error.unwrap();
    assert!(why.contains("did not say why"), "{why}");
}

#[tokio::test]
async fn a_whole_turn_is_stored() {
    let mut script = start();
    let tool = |update: Value| {
        let mut tool = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t" });
        tool.as_object_mut()
            .unwrap()
            .extend(update.as_object().unwrap().clone());
        self::update(ONE, tool)
    };
    let thought = json!({ "type": "text", "text": "hm" });
    let done = json!([{ "type": "content", "content": { "type": "text", "text": "notes.txt" } }]);
    script.extend([
        prompt(ONE, 3),
        update(
            ONE,
            json!({ "sessionUpdate": "agent_thought_chunk", "content": thought }),
        ),
        tool(
            json!({ "sessionUpdate": "tool_call", "title": "ls", "kind": "execute",
            "status": "in_progress", "rawInput": { "CommandLine": "ls" } }),
        ),
        tool(json!({ "status": "completed", "content": done })),
        text(ONE, "One file."),
        update(
            ONE,
            json!({ "sessionUpdate": "usage_update", "used": 1200, "size": 200_000 }),
        ),
        recv(json!({ "id": 3, "result": { "stopReason": "end_turn",
            "usage": { "totalTokens": 30, "inputTokens": 20, "outputTokens": 10 } } })),
    ]);
    script.extend(turn(ONE, 4, "again"));
    let mut chat = chat(&script).await;
    assert_eq!(chat.log(), "", "found, but not started");

    let first = chat.start().await;
    let node = chat.reply(first).await;
    assert_eq!(node.status, NodeStatus::Done, "{:?}", node.content.error);
    let content = &node.content;
    assert_eq!(
        (
            &content.text[..],
            content.thinking.first().map(|t| &t.text[..])
        ),
        ("One file.", Some("hm"))
    );
    let ls = &content.tools[0];
    assert_eq!(
        (ls.kind, ls.result.as_deref()),
        (ToolKind::Command, Some("notes.txt"))
    );
    assert_eq!(ls.input["command"], "ls");
    assert_eq!(content.usage.as_ref().unwrap().total(), 30);
    assert_eq!(content.cost_usd, None, "it names no price");
    let full = json!({ "node_id": first });
    let full = chat.c.call("context.usage", full).await;
    assert_eq!(
        (&full["total_tokens"], &full["max_tokens"]),
        (&json!(1200), &json!(200_000))
    );

    let extra =
        json!({ "account_id": chat.account, "model": "claude-sonnet-5-5", "effort": "low" });
    let (_, second) = chat.c.turn_with(first, "more", extra).await;
    let node = chat.node(second).await;
    assert_eq!(
        (&node.content.text[..], node.status),
        ("again", NodeStatus::Done)
    );
    assert_eq!(node.content.model.as_deref(), Some("claude-sonnet-5-5"));
    assert_eq!(chat.sent("session/new").len(), 1);
    assert_eq!(chat.sent("session/new")[0]["cwd"], json!(chat.env.proj()));
    assert_eq!(chat.prompts(), ["hi", "more"]);
    let order: Vec<String> = (chat.heard().iter())
        .map(|m| match m["params"]["configId"].as_str() {
            Some(id) => format!("{id}={}", m["params"]["value"].as_str().unwrap()),
            None => m["method"].as_str().unwrap().to_owned(),
        })
        .collect();
    let expected = [
        "initialize",
        "session/new",
        "mode=auto",
        "mode=auto",
        "session/prompt",
        "model=claude-sonnet-5-5",
        "thought_level=low",
        "mode=auto",
        "session/prompt",
    ];
    assert_eq!(order, expected);
    assert!(chat.log().starts_with("argv acp\n"), "no other flag");

    let agy = chat.agy().await;
    assert_eq!(agy.cli_version.as_deref(), Some("1.6.0"));
    assert!(!agy.auto_asks && agy.models.iter().any(|m| m.id == "gemini-4-neon"));
    let sonnet = agy
        .models
        .iter()
        .find(|m| m.id == "claude-sonnet-5-5")
        .unwrap();
    assert_eq!(
        sonnet.efforts.first().map(String::as_str),
        Some("low"),
        "lowest first"
    );
}

#[tokio::test]
async fn a_yes_is_for_that_one_call() {
    let mut script = start();
    script.extend(asks(3));
    script.extend([chooses("once"), text(ONE, "Gone."), ends(3, "end_turn")]);
    let mut chat = chat(&script).await;
    let id = chat.start().await;
    let card = chat.c.control_request().await;
    assert_eq!((card.allow, card.kind), (Allow::Once, ToolKind::Command));
    assert_eq!(card.input["command"], "rm build");
    assert_eq!(
        card.details,
        ["in the folder /etc", "Antigravity says: Clean up"]
    );
    let yes = json!({ "request_id": card.request_id, "decision": "allow" });
    chat.c.call("permission.respond", yes).await;
    let node = chat.reply(id).await;
    assert_eq!(node.content.text, "Gone.", "{:?}", node.content.error);
    let outcome = node.content.tools[0].permission.as_ref().unwrap().outcome;
    assert_eq!(outcome, PermissionOutcome::Allowed);
}

#[tokio::test]
async fn a_form_takes_a_list_and_leaves_out_what_was_left_empty() {
    let of = |values: Value| json!({ "type": "string", "enum": values });
    let schema = json!({ "type": "object", "required": ["db"], "properties": {
        "db": { "type": "array", "description": "Which?", "items": of(json!(["a", "b", "a, b"])) },
        "why": of(json!(["x"])), "name": { "type": "string" } } });
    let ask = json!({ "sessionId": ONE, "mode": "form", "message": "", "requestedSchema": schema });
    let mut script = start();
    script.extend([
        prompt(ONE, 3),
        recv(json!({ "id": 90, "method": "elicitation/create", "params": ask })),
        send(json!({ "id": 90, "result": { "action": "accept", "content": { "db": ["a, b", "a"] } } })),
        ends(3, "end_turn"),
    ]);
    let mut chat = chat(&script).await;
    let id = chat.start().await;
    let card = chat.c.control_request().await;
    assert_eq!((card.allow, card.kind), (Allow::Once, ToolKind::Question));
    assert!(
        card.details[0].contains("only be left empty"),
        "{:?}",
        card.details
    );
    let mut input = card.input.clone();
    assert_eq!(input["questions"][0]["multiSelect"], true);
    input["answers"] = json!({ "Which?": ["a, b", "a"], "why": null, "name": null });
    let yes = json!({ "request_id": card.request_id, "decision": "allow", "updated_input": input });
    chat.c.call("permission.respond", yes).await;
    let node = chat.reply(id).await;
    assert_eq!(node.status, NodeStatus::Done, "{:?}", node.content.error);
    let said = chat.heard().into_iter().find(|m| m["id"] == 90).unwrap();
    assert_eq!(said["result"]["content"], json!({ "db": ["a, b", "a"] }));
}

#[tokio::test]
async fn a_no_with_words_is_heard_before_the_turn_goes_on() {
    let mut script = start();
    script.extend(asks(3));
    script.extend([
        prompt(ONE, 4),
        chooses("no"),
        text(ONE, "Kept."),
        ends(3, "end_turn"),
        ends(4, "end_turn"),
    ]);
    let mut chat = chat(&script).await;
    let id = chat.start().await;
    let card = chat.c.control_request().await;
    let no = json!({ "request_id": card.request_id, "decision": "deny", "message": "I need it" });
    chat.c.call("permission.respond", no).await;
    let node = chat.reply(id).await;
    assert_eq!(node.content.text, "Kept.", "{:?}", node.content.error);
    let outcome = node.content.tools[0].permission.as_ref().unwrap().outcome;
    assert_eq!(outcome, PermissionOutcome::Denied);
    assert_eq!(
        chat.prompts(),
        ["hi", "The user said no to that: I need it"]
    );
}

#[tokio::test]
async fn an_unanswered_form_is_declined_with_the_word_that_the_user_is_away() {
    let schema = json!({ "type": "object", "required": ["db"], "properties": {
        "db": { "type": "string", "description": "Which?", "enum": ["a", "b"] } } });
    let ask = json!({ "sessionId": ONE, "mode": "form", "message": "", "requestedSchema": schema });
    let mut script = start();
    script.extend([
        prompt(ONE, 3),
        recv(json!({ "id": 90, "method": "elicitation/create", "params": ask })),
        prompt(ONE, 4),
        send(json!({ "id": 90, "result": { "action": "decline" } })),
        text(ONE, "I took a."),
        ends(3, "end_turn"),
        ends(4, "end_turn"),
    ]);
    let mut chat = chat(&script).await;
    for (key, value) in [
        ("permission_timeout_secs", json!(1)),
        ("questions_wait", json!(false)),
    ] {
        let set = json!({ "scope": "global", "key": key, "value": value });
        chat.c.call("settings.set", set).await;
    }
    let id = chat.start().await;
    let node = chat.reply(id).await;
    assert_eq!(node.content.text, "I took a.", "{:?}", node.content.error);
    assert_eq!(
        chat.prompts(),
        [
            "hi",
            "The user is away. Decide yourself and say what you assumed. This is not a yes to anything \
             that needs their permission."
        ]
    );
}

#[tokio::test]
async fn stop_ends_the_turn_and_the_chat_goes_on() {
    let mut script = start();
    script.extend(asks(3));
    script.extend([
        send(json!({ "method": "session/cancel", "params": { "sessionId": ONE } })),
        send(json!({ "id": 90, "result": { "outcome": { "outcome": "cancelled" } } })),
        ends(3, "cancelled"),
    ]);
    script.extend(turn(ONE, 4, "again"));
    let mut chat = chat(&script).await;
    let id = chat.start().await;
    chat.c.control_request().await;
    chat.c.call("turn.cancel", json!({ "node_id": id })).await;
    let stopped = chat.reply(id).await.content;
    assert_eq!(stopped.end, Some(EndReason::Cancelled));
    let outcome = stopped.tools[0].permission.as_ref().unwrap().outcome;
    assert_eq!(outcome, PermissionOutcome::Cancelled);
    let next = chat.says(id, chat.account, "go on").await;
    assert_eq!(chat.reply(next).await.content.text, "again");
    assert_eq!(chat.sent("session/new").len(), 1, "the same session");
}

#[tokio::test]
async fn a_crash_ends_the_reply_and_says_why() {
    let mut chat = chat_with(&start(), "FAKE_ACP_EXIT_ON=session/prompt").await;
    let id = chat.start().await;
    let content = chat.reply(id).await.content;
    assert_eq!(content.end, Some(EndReason::Crashed));
    let why = content.error.unwrap();
    assert!(
        why.contains("Antigravity ended") && why.contains("told to exit"),
        "{why}"
    );
}

#[tokio::test]
async fn the_mode_is_the_one_agy_reports() {
    let mut script = start();
    for entry in &mut script {
        let options = &mut entry["msg"]["result"]["configOptions"];
        for option in options.as_array_mut().into_iter().flatten() {
            if option["id"] == "mode" {
                let modes = option["options"].as_array_mut().unwrap();
                modes.retain(|m| m["value"] != "auto");
            }
        }
    }
    let yolo = json!({ "sessionUpdate": "current_mode_update", "currentModeId": "yolo" });
    script.extend(turn(ONE, 3, "asked first"));
    script.extend([prompt(ONE, 4), update(ONE, yolo)]);
    let mut chat = chat(&script).await;
    let first = chat.start().await;
    assert_eq!(chat.reply(first).await.status, NodeStatus::Done);
    assert!(chat.agy().await.auto_asks);
    let second = chat.says(first, chat.account, "go on").await;
    let node = chat.reply(second).await;
    assert_eq!(node.status, NodeStatus::Error);
    assert!(node.content.error.unwrap().contains("yolo"));
}

#[tokio::test]
async fn a_stricter_mode_that_agy_picks_itself_is_told() {
    let plan = json!({ "sessionUpdate": "current_mode_update", "currentModeId": "plan" });
    let mut script = start();
    script.extend([prompt(ONE, 3), update(ONE, plan), text(ONE, "a plan")]);
    script.push(ends(3, "end_turn"));
    let mut chat = chat(&script).await;
    let first = chat.start().await;
    let node = chat.reply(first).await;
    assert_eq!(node.status, NodeStatus::Done);
    let row = &node.content.tools[0];
    assert!(row.name.contains("mode plan, not auto"), "{}", row.name);
    assert!(row.result.as_ref().unwrap().contains("only plans"));
}

#[tokio::test]
async fn after_a_restart_the_session_goes_on_and_a_branch_gets_the_history() {
    let mut script = start();
    script.extend(turn(ONE, 3, "PINEAPPLE"));
    script.extend(opens("session/resume", ONE));
    let mut chat = chat(&script).await;
    let first = chat.start().await;
    chat.reply(first).await;
    chat.restart().await;
    let second = chat.says(first, chat.account, "again").await;
    let node = chat.reply(second).await;
    assert_eq!(node.status, NodeStatus::Done, "{:?}", node.content.error);
    assert!(!node.content.resume_fallback);
    assert_eq!(chat.sent("session/resume").len(), 1);
    assert_eq!(chat.prompts(), ["hi", "again"]);

    let branch = json!({ "node_id": first, "prompt": "else" });
    let branch = match chat.c.try_call("turn.send", branch).await {
        Ok(started) => started["assistant_node"]["id"].as_i64().unwrap(),
        Err(e) => panic!("{e:?}"),
    };
    chat.reply(branch).await;
    assert_eq!(chat.sent("session/resume").len(), 1);
    let prompts = chat.prompts();
    let last = prompts.last().unwrap();
    assert!(
        last.contains("PINEAPPLE") && last.ends_with("else"),
        "{last}"
    );
    assert!(!last.contains("again"), "{last}");
}

async fn answered_once(extra: &str) -> (Chat, i64) {
    const TWO: &str = "00000000-0000-0000-0000-000000000002";
    let mut chat = chat(&[start(), turn(ONE, 3, "PINEAPPLE")].concat()).await;
    let first = chat.start().await;
    chat.reply(first).await;
    let as_two = |e: Value| serde_json::from_str(&e.to_string().replace(ONE, TWO)).unwrap();
    let mut script: Vec<Value> = start().into_iter().map(as_two).collect();
    script.extend(opens("session/resume", ONE));
    script.extend([prompt(ONE, 4), text(ONE, "went on")]);
    script.extend(turn(TWO, 5, "read it"));
    agy_bin(&chat.env, &script, extra);
    chat.restart().await;
    (chat, first)
}

async fn read_the_history(chat: &mut Chat, id: i64) {
    let node = chat.reply(id).await;
    assert_eq!(node.status, NodeStatus::Done, "{:?}", node.content.error);
    assert_eq!(node.content.text, "read it");
    let prompts = chat.prompts();
    let last = prompts.last().unwrap();
    assert!(
        last.contains("PINEAPPLE") && !last.contains("Bananas"),
        "{last}"
    );
}

#[tokio::test]
async fn of_two_branches_at_once_one_has_the_session_and_the_other_the_history() {
    for silent in ["", "FAKE_ACP_SILENT=session/resume"] {
        let (mut chat, first) = answered_once(silent).await;
        let one = chat.says(first, chat.account, "Bananas").await;
        let two = chat.says(first, chat.account, "two").await;
        read_the_history(&mut chat, two).await;
        assert_eq!(chat.sent("session/resume").len(), 1);
        if silent.is_empty() {
            assert_eq!(chat.sent("session/new").len(), 2, "one of before");
            let goes_on = async {
                while chat.node(one).await.content.text != "went on" {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            };
            timeout(Duration::from_secs(10), goes_on).await.unwrap();
        }
        assert_eq!(chat.node(one).await.status, NodeStatus::Streaming);
    }
}

#[tokio::test]
async fn a_daemon_that_ends_in_a_reply_leaves_no_session_to_go_on_with() {
    let (mut chat, first) = answered_once("").await;
    chat.says(first, chat.account, "Bananas").await;
    chat.c
        .wait_event(|e| matches!(e, Event::AssistantDelta { .. }))
        .await;
    chat.restart().await;
    let branch = chat.says(first, chat.account, "two").await;
    read_the_history(&mut chat, branch).await;
    assert_eq!(chat.sent("session/resume").len(), 1);
}

#[tokio::test]
async fn an_idle_chat_keeps_its_session_while_another_one_works_in_the_process() {
    const TWO: &str = "00000000-0000-0000-0000-000000000002";
    let mut reply = opened();
    reply["sessionId"] = json!(TWO);
    let mut script = [start(), turn(ONE, 3, "one")].concat();
    let mut new = send_new();
    new["msg"]["id"] = json!(50);
    script.extend([new, recv(json!({ "id": 50, "result": reply }))]);
    script.extend([prompt(TWO, 4), text(TWO, "works")]);
    script.extend(turn(ONE, 5, "again"));
    let mut chat = chat(&script).await;
    let first = chat.start().await;
    chat.reply(first).await;
    let other = chat.c.new_chat(chat.project).await;
    let works = chat.says(other, chat.account, "two").await;
    let is_text =
        |e: &Event| matches!(e, Event::AssistantDelta { node_id, .. } if *node_id == works);
    chat.c.wait_event(is_text).await;
    let none = json!({ "scope": "global", "key": "live_memory_mb", "value": 0 });
    chat.c.call("settings.set", none).await;
    let next = chat.says(first, chat.account, "go on").await;
    let node = chat.reply(next).await;
    assert_eq!(node.content.text, "again", "{:?}", node.content.error);
    assert_eq!(chat.sent("session/close").len(), 0);
    assert_eq!(chat.sent("session/resume").len(), 0);
}

fn mode_set(session: &str, before: &[Value]) -> Vec<Value> {
    let mut options = opened()["configOptions"].take();
    let all = options.as_array_mut().unwrap();
    let mode = all.iter_mut().find(|o| o["id"] == "mode").unwrap();
    mode["currentValue"] = json!("auto");
    let mut all = vec![send(
        json!({ "id": 60, "method": "session/set_config_option", "params": { "sessionId": session } }),
    )];
    all.extend(before.iter().cloned());
    all.push(recv(
        json!({ "id": 60, "result": { "configOptions": options } }),
    ));
    all
}

#[tokio::test]
async fn a_late_word_does_not_fail_the_next_message() {
    let late = [text(ONE, "by the way")];
    for (opening, sending) in [(&late[..], &[][..]), (&[], &late)] {
        let mut script = start();
        script.extend(mode_set(ONE, opening));
        script.extend(mode_set(ONE, sending));
        script.extend(turn(ONE, 3, "one"));
        let mut chat = chat(&script).await;
        let first = chat.start().await;
        let node = chat.reply(first).await;
        assert_eq!(node.status, NodeStatus::Done, "{:?}", node.content.error);
        assert_eq!(node.content.text, "one");
    }
}

#[tokio::test]
async fn a_resumed_session_that_talks_by_itself_is_left_for_a_new_one() {
    const TWO: &str = "00000000-0000-0000-0000-000000000002";
    let (mut chat, first) = answered_once("").await;
    let as_two = |e: Value| serde_json::from_str(&e.to_string().replace(ONE, TWO)).unwrap();
    let mut script: Vec<Value> = start().into_iter().map(as_two).collect();
    script.extend(opens("session/resume", ONE));
    script.extend(mode_set(ONE, &[text(ONE, "still here")]));
    script.extend(turn(TWO, 5, "read it"));
    agy_bin(&chat.env, &script, "");
    chat.restart().await;
    let next = chat.says(first, chat.account, "Bananas").await;
    let node = chat.reply(next).await;
    assert_eq!(node.content.text, "read it", "{:?}", node.content.error);
    assert_eq!(chat.sent("session/resume").len(), 1);
    assert!(chat.prompts().last().unwrap().contains("PINEAPPLE"));
}

#[tokio::test]
async fn a_lost_session_is_replayed_once() {
    let mut script = start();
    script.extend(turn(ONE, 3, "PINEAPPLE"));
    let gone = json!({ "code": -32002, "message": "Resource not found" });
    script.push(send(json!({ "id": 9, "method": "session/resume" })));
    script.push(recv(json!({ "id": 9, "error": gone })));
    let mut chat = chat(&script).await;
    let first = chat.start().await;
    chat.reply(first).await;
    chat.restart().await;
    let second = chat.says(first, chat.account, "again").await;
    let node = chat.reply(second).await;
    assert_eq!(node.status, NodeStatus::Done, "{:?}", node.content.error);
    assert!(node.content.resume_fallback);
    let prompts = chat.prompts();
    assert_eq!(prompts.len(), 2);
    for part in ["hi", "PINEAPPLE", "again"] {
        assert!(prompts[1].contains(part), "{}", prompts[1]);
    }
}

#[tokio::test]
async fn a_chat_goes_from_claude_to_antigravity_and_back() {
    let mut script = start();
    script.extend(turn(ONE, 3, "PINEAPPLE"));
    let mut chat = chat(&script).await;
    let claude = chat.says(chat.root, 1, "first words").await;
    let said = chat.reply(claude).await.content.text;
    let agy = chat.says(claude, chat.account, "over to you").await;
    let node = chat.reply(agy).await;
    assert_eq!(
        (&node.content.text[..], node.account_id),
        ("PINEAPPLE", chat.account)
    );
    let told = &chat.prompts()[0];
    assert!(
        told.contains("first words") && told.contains(said.trim()),
        "{told}"
    );
    assert!(told.ends_with("over to you"), "{told}");

    let back = chat.says(agy, 1, "and back").await;
    assert_eq!(chat.reply(back).await.status, NodeStatus::Done);
    let told = last_stdin(&chat.env);
    assert!(chat.env.log().contains("PINEAPPLE"), "{told}");
}

#[tokio::test]
async fn the_models_come_when_asked_for() {
    let mut chat = chat(&start()).await;
    assert!(chat.agy().await.models.is_empty());
    let account = json!({ "account_id": chat.account });
    chat.c.call("account.models", account.clone()).await;
    let known = |e: &Event| {
        matches!(e, Event::AccountsUpdated { accounts }
        if accounts.iter().any(|a| a.driver == Driver::Antigravity && !a.models.is_empty()))
    };
    chat.c.wait_event(known).await;
    chat.c.call("account.models", account).await;
    assert_eq!(chat.sent("session/new").len(), 1, "they are known");
    assert!(chat.prompts().is_empty());
    let nobody = json!({ "account_id": 77 });
    assert!(chat.c.try_call("account.models", nobody).await.is_err());
    let known = chat.agy().await.models;
    chat.env.restart().await;
    chat.c = chat.env.client().await;
    assert_eq!(chat.agy().await.models, known, "the next daemon has them");
}

#[tokio::test]
async fn what_it_cannot_do_is_refused_before_anything_is_stored() {
    let mut script = start();
    script.extend(turn(ONE, 3, "done"));
    let mut chat = chat(&script).await;
    let account = json!({ "account_id": chat.account });
    let limits = chat.c.call("usage.refresh", account).await;
    assert_eq!(limits, json!([]));
    let id = chat.start().await;
    chat.reply(id).await;
    let before = chat.c.nodes(chat.project).await.len();
    let image =
        json!({ "kind": "image", "name": "a.png", "media_type": "image/png", "data": PNG_B64 });
    let bypass = json!({ "node_id": id, "mode": "bypass" });
    chat.c.call("chat.set_mode", bypass).await;
    for (method, params, why) in [
        (
            "turn.send",
            json!({ "node_id": id, "prompt": "x" }),
            "no Bypass mode",
        ),
        (
            "aside.ask",
            json!({ "node_id": id, "prompt": "x" }),
            "not available",
        ),
        (
            "chat.describe",
            json!({ "node_id": chat.root }),
            "not available",
        ),
    ] {
        let (_, message) = chat.c.try_call(method, params).await.unwrap_err();
        assert!(message.contains(why), "{method}: {message}");
    }
    let auto = json!({ "node_id": id, "mode": PermissionMode::Auto });
    chat.c.call("chat.set_mode", auto).await;
    let send = json!({ "node_id": id, "prompt": "x", "attachments": [image] });
    let (_, message) = chat.c.try_call("turn.send", send).await.unwrap_err();
    assert!(message.contains("no images"), "{message}");
    assert_eq!(chat.c.nodes(chat.project).await.len(), before);
    assert!(!chat.log().contains("argv usage"));
}

#[tokio::test]
async fn compact_is_refused_before_anything_is_stored_or_sent() {
    let script = [start(), turn(ONE, 3, "Hello")].concat();
    let mut chat = chat(&script).await;
    let id = chat.start().await;
    let node = chat.reply(id).await;
    let before = chat.c.nodes(chat.project).await.len();
    for (method, params) in [
        (
            "turn.send",
            json!({ "node_id": id, "prompt": " /compact " }),
        ),
        (
            "turn.send",
            json!({ "node_id": id, "prompt": "/compact keep the tests" }),
        ),
        (
            "turn.resend",
            json!({ "node_id": node.parent_id, "prompt": "/compact" }),
        ),
    ] {
        let (_, why) = chat.c.try_call(method, params).await.unwrap_err();
        assert_eq!(why, "/compact is not available with Antigravity");
    }
    assert_eq!(chat.c.nodes(chat.project).await.len(), before);
    assert_eq!(chat.prompts(), ["hi"]);
}

#[tokio::test]
async fn limits_come_from_agy_once_its_login_has_opened_a_session() {
    let answer = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../dev/fixtures/agy/usage.json"
    );
    let script = [start(), turn(ONE, 3, "Hello")].concat();
    let mut chat = chat_with(&script, &format!("FAKE_ACP_USAGE='{answer}'")).await;
    let id = chat.start().await;
    chat.reply(id).await;
    chat.c.call("usage.refresh", json!({})).await;
    let usage = timeout(Duration::from_secs(10), async {
        loop {
            let all = chat.c.call("usage.limits", json!({})).await;
            let of_agy = |u: &&Value| u["account_id"] == chat.account;
            if let Some(usage) = all.as_array().unwrap().iter().find(of_agy) {
                return usage.clone();
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });
    let usage = usage.await.expect("the limits of agy");
    let week = &usage["windows"][0];
    assert_eq!(
        (&week["id"], &week["label"]),
        (&json!("gemini-weekly"), &json!("This week"))
    );
    assert_eq!(week["group"], "Gemini Models");
    assert_eq!(
        week["resets_at"], 1_798_267_908_000_i64,
        "2026-12-26T06:51:48Z"
    );
    assert!((week["used"].as_f64().unwrap() - 0.994).abs() < 0.001);
    assert_eq!(usage["windows"].as_array().unwrap().len(), 4);
    assert_eq!(chat.log().matches("argv usage --json").count(), 1);
}

#[tokio::test]
async fn an_agy_installed_while_the_daemon_runs_is_found() {
    let mut env = Env::new("allow").await;
    env.agy_bin = Some(env.dir.path().join("agy.sh"));
    env.restart().await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let account = json!({ "driver": "antigravity", "name": "Antigravity" });
    let account = c.call("account.add", account).await["id"].clone();
    let send = json!({ "node_id": root, "prompt": "hi", "account_id": account });
    let (_, why) = c.try_call("turn.send", send.clone()).await.unwrap_err();
    assert!(why.contains("Antigravity is not installed"), "{why}");
    agy_bin(&env, &start(), "");
    c.call("turn.send", send).await;
}

#[tokio::test]
async fn not_installed_and_signed_out_say_so() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let accounts = c.call("account.list", json!({})).await;
    assert_eq!(accounts.as_array().unwrap().len(), 1, "none was found");
    let account = json!({ "driver": "antigravity", "name": "Antigravity" });
    let account = c.call("account.add", account).await["id"].clone();
    let send = json!({ "node_id": root, "prompt": "hi", "account_id": account });
    let (_, why) = c.try_call("turn.send", send).await.unwrap_err();
    assert!(why.contains("Antigravity is not installed"), "{why}");

    let mut script: Vec<Value> = start().into_iter().take(2).collect();
    let error = json!({ "code": -32000, "message": "Authentication required" });
    script.push(send_new());
    script.push(recv(json!({ "id": 2, "error": error })));
    let mut chat = chat(&script).await;
    let id = chat.start().await;
    let content = chat.reply(id).await.content;
    assert_eq!(content.end, Some(EndReason::Auth));
    let why = content.error.unwrap();
    assert!(why.contains("signed out. Run `agy` in a terminal"), "{why}");
}

fn send_new() -> Value {
    send(json!({ "id": 2, "method": "session/new", "params": {} }))
}

#[tokio::test]
async fn a_chat_with_agy_goes_to_another_folder_as_text() {
    const TWO: &str = "00000000-0000-0000-0000-000000000002";
    let script = [
        start_without("fork"),
        turn(ONE, 3, "one"),
        opens("session/new", TWO),
        turn(TWO, 51, "two"),
    ];
    let mut chat = chat(&script.concat()).await;
    let first = chat.start().await;
    assert_eq!(chat.reply(first).await.content.text, "one");
    let [there] = folders(&chat.env, ["there"]);
    let proj = chat.env.proj();
    chat.moves(first, &proj, &there).await;
    let second = chat.says(first, chat.account, "on").await;
    let second = chat.reply(second).await;
    assert_eq!(second.content.text, "two", "{:?}", second.content.error);
    assert_eq!(chat.sent("session/fork"), [Value::Null; 0]);
    let opened = chat.sent("session/new").pop().unwrap();
    assert_eq!(opened["cwd"], json!(there));
    assert_eq!(chat.sent("session/resume"), [Value::Null; 0]);
    let told = chat.prompts().pop().unwrap();
    assert!(told.contains("Assistant: one"), "{told}");
}

#[tokio::test]
async fn a_folder_with_files_for_agy_is_asked_about_before_its_first_session() {
    let script = [start(), turn(ONE, 3, "one"), turn(ONE, 4, "two")].concat();
    let mut chat = chat(&script).await;
    let rules = chat.env.proj().join(".agents/rules");
    std::fs::create_dir_all(&rules).unwrap();
    std::fs::write(rules.join("a.md"), "be kind").unwrap();
    let project = chat.project;
    let about = |driver: &str| json!({ "project_id": project, "driver": driver });
    let yes = |driver: &str, seen: &Value| json!({ "project_id": project, "driver": driver, "answer": "yes", "seen": seen });
    let hi =
        |node: i64, account: i64| json!({ "node_id": node, "prompt": "hi", "account_id": account });

    let claude = chat.c.call("folder.get", about("claude")).await;
    assert_eq!(claude["files"], json!([]), "none of Claude's");
    chat.c
        .call("folder.answer", yes("claude", &claude["seen"]))
        .await;
    let before = chat.c.nodes(project).await;
    let refused = chat
        .c
        .try_call("turn.send", hi(chat.root, chat.account))
        .await;
    assert_eq!(refused.unwrap_err().0, "folder_question");
    assert_eq!(chat.c.nodes(project).await, before, "nothing is stored");
    assert_eq!(chat.log(), "", "and nothing started");

    let card = chat.c.call("folder.get", about("antigravity")).await;
    assert_eq!(card["found"][0]["text"], "be kind");
    let said = chat
        .c
        .call("folder.answer", yes("antigravity", &card["seen"]))
        .await;
    assert_eq!(said["answer"], "yes");
    let first = chat.start().await;
    assert_eq!(chat.reply(first).await.content.text, "one");

    std::fs::write(rules.join("b.md"), "run x").unwrap();
    let refused = chat.c.try_call("turn.send", hi(first, chat.account)).await;
    let (code, why) = refused.unwrap_err();
    assert_eq!(code, "folder_question");
    assert!(why.contains(".agents/rules/b.md is new"), "{why}");
}

#[tokio::test]
async fn a_saved_prompt_that_could_not_be_stored_leaves_the_session_for_the_next_send() {
    let (mut chat, first) = answered_once("").await;
    let save = json!({ "node_id": first, "text": "Bananas" });
    let prompt = chat.c.ask("inbox.save", save).await;
    let send = json!({ "saved_prompt_id": prompt["id"] });
    let db = chat.env.db();
    db.refuse("INSERT ON nodes");
    let failed = chat.c.try_ask("inbox.send", send.clone()).await;
    assert_eq!(failed.unwrap_err().0, "internal");
    db.stop_refusing();

    chat.c.ask("inbox.send", send).await;
    chat.c
        .wait_event(|e| matches!(e, Event::AssistantDelta { .. }))
        .await;
    assert_eq!(chat.sent("session/resume").len(), 1);
    assert_eq!(chat.prompts().last().unwrap(), "Bananas", "no history");
}

#[tokio::test]
async fn antigravity_is_told_how_to_draw_beside_the_first_message() {
    let mut script = start();
    script.extend(turn(ONE, 51, "a"));
    script.extend(turn(ONE, 52, "b"));
    let mut chat = chat(&script).await;
    let first = chat.start().await;
    chat.reply(first).await;
    let next = chat.says(first, chat.account, "more").await;
    chat.reply(next).await;
    assert_eq!(chat.prompts(), ["hi", "more"]);
    let sent = chat.blocks();
    let along = sent[0].last().unwrap();
    assert!(along.contains("Not from the user"), "{along}");
    assert!(along.contains("`root` first"), "{along}");
    assert_eq!(sent[1], ["more"]);
}

#[tokio::test]
async fn after_a_restart_antigravity_is_not_told_again() {
    let mut script = start();
    script.extend(turn(ONE, 3, "PINEAPPLE"));
    script.extend(opens("session/resume", ONE));
    let mut chat = chat(&script).await;
    let first = chat.start().await;
    chat.reply(first).await;
    chat.restart().await;
    let second = chat.says(first, chat.account, "again").await;
    chat.reply(second).await;
    let sent = chat.blocks();
    assert_eq!(
        (sent[0].len(), &sent[1][..]),
        (3, &["again".to_owned()][..])
    );
}

const COPY: &str = "00000000-0000-0000-0000-000000000003";

fn start_without(ability: &str) -> Vec<Value> {
    let mut script = start();
    for entry in &mut script {
        let abilities = &mut entry["msg"]["result"]["agentCapabilities"]["sessionCapabilities"];
        if let Some(abilities) = abilities.as_object_mut() {
            assert!(abilities.remove(ability).is_some());
        }
    }
    script
}

#[tokio::test]
async fn agy_is_told_all_folders_of_a_chat_and_a_chat_from_before_opens_as_it_did() {
    for (is_from_before, other, beside) in [
        (true, false, &[][..]),
        (false, false, &["home"]),
        (false, true, &["b", "home"]),
        (true, true, &["b"]),
    ] {
        let mut chat = chat(&[start(), turn(ONE, 3, "one")].concat()).await;
        let [b] = folders(&chat.env, ["b"]);
        if other {
            chat.c.ask("repo.add", named(chat.root, &b)).await;
        }
        if is_from_before {
            let old = "UPDATE projects SET home = NULL, rules_go = 'repo'";
            chat.env.db().run(old);
        }
        let path = |name: &&str| match *name {
            "home" => chat.home(),
            _ => b.clone(),
        };
        let beside: Vec<_> = beside.iter().map(path).collect();
        let mut opens = json!({ "cwd": chat.env.proj(), "mcpServers": ["clerse"] });
        if !beside.is_empty() {
            opens["additionalDirectories"] = json!(beside);
        }
        let first = chat.start().await;
        chat.has_done(first).await;
        assert_eq!(chat.opened("session/new"), [opens]);
        let line = (!is_from_before).then(|| chat.where_rules_go());
        let sent = chat.blocks().remove(0);
        let (figures, before) = sent.split_last().unwrap();
        assert!(figures.contains("the app: figures"), "{figures}");
        let want: Vec<_> = line.into_iter().chain(["hi".into()]).collect();
        assert_eq!(before, want);
    }
}

#[tokio::test]
async fn a_chat_moves_in_a_copy_of_its_agy_session_and_goes_on_in_that() {
    let script = [
        start(),
        turn(ONE, 3, "one"),
        opens("session/fork", COPY),
        turn(COPY, 4, "two"),
    ];
    let mut chat = chat(&script.concat()).await;
    let first = chat.start().await;
    chat.has_done(first).await;
    let [there, b] = folders(&chat.env, ["there", "b"]);
    let proj = chat.env.proj();
    chat.moves(first, &proj, &there).await;
    chat.c.ask("repo.add", named(first, &b)).await;
    let second = chat.says(first, chat.account, "on").await;
    let second = chat.has_done(second).await;
    assert_eq!(second.content.text, "two");
    assert!(!second.content.resume_fallback && second.content.replayed.is_none());
    let beside = json!([b, chat.home()]);
    let mut opened = json!({ "sessionId": ONE, "cwd": there, "mcpServers": ["clerse"],
        "additionalDirectories": beside });
    assert_eq!(chat.opened("session/fork"), [opened.clone()]);
    assert_eq!(chat.blocks()[1], [chat.where_rules_go(), "on".into()]);
    let message = chat.node(second.parent_id.unwrap()).await.content;
    assert_eq!((&message.text[..], message.attachments.len()), ("on", 0));

    let script = [
        start(),
        opens("session/resume", COPY),
        turn(COPY, 4, "three"),
    ];
    agy_bin(&chat.env, &script.concat(), "");
    chat.restart().await;
    let third = chat.says(second.id, chat.account, "more").await;
    assert_eq!(chat.has_done(third).await.content.text, "three");
    opened["sessionId"] = json!(COPY);
    assert_eq!(chat.opened("session/resume"), [opened]);
    assert_eq!(chat.blocks()[2], ["more"]);
    assert_eq!(chat.sent("session/new").len(), 1);
}

#[tokio::test]
async fn a_move_leaves_the_agy_session_to_whoever_goes_on_from_the_same_reply() {
    let script = [
        start(),
        turn(ONE, 3, "one"),
        opens("session/fork", COPY),
        turn(COPY, 4, "two"),
        turn(ONE, 5, "back"),
    ];
    let mut chat = chat(&script.concat()).await;
    let first = chat.start().await;
    chat.has_done(first).await;
    let [there] = folders(&chat.env, ["there"]);
    let proj = chat.env.proj();
    chat.moves(first, &proj, &there).await;
    let second = chat.says(first, chat.account, "on").await;
    assert_eq!(chat.has_done(second).await.content.text, "two");
    chat.moves(first, &there, &proj).await;
    let branch = chat.says(first, chat.account, "else").await;
    assert_eq!(chat.has_done(branch).await.content.text, "back");
    assert_eq!(chat.prompts(), ["hi", "on", "else"]);
}

#[tokio::test]
async fn a_retry_right_after_a_move_takes_the_history_to_the_new_folder() {
    const AGAIN: &str = "00000000-0000-0000-0000-000000000004";
    let script = [
        start(),
        turn(ONE, 3, "one"),
        opens("session/fork", COPY),
        turn(COPY, 4, "two"),
        opens("session/new", AGAIN),
        turn(AGAIN, 5, "again"),
    ];
    let mut chat = chat(&script.concat()).await;
    let first = chat.start().await;
    chat.has_done(first).await;
    let [there] = folders(&chat.env, ["there"]);
    let proj = chat.env.proj();
    chat.moves(first, &proj, &there).await;
    let second = chat.says(first, chat.account, "on").await;
    let message = chat.has_done(second).await.parent_id;
    let again = json!({ "node_id": message });
    let again = chat.c.call("turn.resend", again).await;
    let again = again["assistant_node"]["id"].as_i64().unwrap();
    assert_eq!(chat.has_done(again).await.content.text, "again");
    assert_eq!(chat.sent("session/fork").len(), 1);
    let opened = json!({ "cwd": there, "mcpServers": ["clerse"],
        "additionalDirectories": [chat.home()] });
    assert_eq!(chat.opened("session/new")[1], opened);
    let told = &chat.blocks()[2];
    assert_eq!(told[0], chat.where_rules_go());
    assert!(told[1].contains("Assistant: one"), "{told:?}");
    assert!(told[1].ends_with("\n\non"), "{told:?}");
    assert!(!told[1].contains("Assistant: two"), "{told:?}");
}

#[tokio::test]
async fn a_move_that_makes_no_copy_goes_as_text() {
    const TWO: &str = "00000000-0000-0000-0000-000000000002";
    let error = json!({ "code": -32603, "message": "Quittenbaum" });
    for answer in [
        json!({ "id": 9, "error": error }),
        json!({ "id": 9, "result": {} }),
        json!({ "id": 9, "result": { "sessionId": ONE } }),
    ] {
        let script = [
            start(),
            turn(ONE, 3, "one"),
            vec![
                send(json!({ "id": 9, "method": "session/fork" })),
                recv(answer.clone()),
            ],
            opens("session/new", TWO),
            turn(TWO, 5, "two"),
        ];
        let mut chat = chat(&script.concat()).await;
        let first = chat.start().await;
        chat.has_done(first).await;
        let [there] = folders(&chat.env, ["there"]);
        let proj = chat.env.proj();
        chat.moves(first, &proj, &there).await;
        let second = chat.says(first, chat.account, "on").await;
        assert_eq!(chat.has_done(second).await.content.text, "two", "{answer}");
        assert_eq!(chat.sent("session/fork").len(), 1);
        assert_eq!(chat.sent("session/new")[1]["cwd"], json!(there));
        let told = &chat.blocks()[1];
        assert_eq!(told[0], chat.where_rules_go());
        assert!(told[1].contains("Assistant: one"), "{told:?}");
    }
}

#[tokio::test]
async fn an_agy_that_takes_one_folder_only_gets_no_message_for_more() {
    let script = [start_without("additionalDirectories"), turn(ONE, 3, "one")].concat();
    let mut chat = chat(&script).await;
    let old = "UPDATE projects SET home = NULL, rules_go = 'repo'";
    chat.env.db().run(old);
    let first = chat.start().await;
    chat.has_done(first).await;
    let [b] = folders(&chat.env, ["b"]);
    chat.c.ask("repo.add", named(first, &b)).await;
    let second = chat.says(first, chat.account, "on").await;
    let refused = chat.reply(second).await;
    let why = format!(
        "Antigravity 1.6.0 can work in one folder only, but this chat also has {}. Nothing was \
         sent. Update Antigravity, or pick another account, then send again.",
        b.display()
    );
    assert_eq!(refused.content.error, Some(why));
    assert_eq!(chat.prompts(), ["hi"]);
    assert_eq!(chat.sent("session/new").len(), 1);
    assert_eq!(chat.sent("session/resume"), [Value::Null; 0]);
}

#[tokio::test]
async fn a_repo_that_is_added_reaches_the_same_agy_session() {
    let script = [
        start(),
        turn(ONE, 3, "one"),
        opens("session/resume", ONE),
        turn(ONE, 4, "two"),
    ];
    let mut chat = chat(&script.concat()).await;
    let first = chat.start().await;
    chat.has_done(first).await;
    chat.c.parked().await;
    let [b] = folders(&chat.env, ["b"]);
    chat.c.ask("repo.add", named(first, &b)).await;
    let second = chat.says(first, chat.account, "on").await;
    let second = chat.has_done(second).await;
    assert_eq!(second.content.text, "two");
    assert!(!second.content.resume_fallback);
    let opened = json!({ "sessionId": ONE, "cwd": chat.env.proj(), "mcpServers": ["clerse"],
        "additionalDirectories": [b, chat.home()] });
    assert_eq!(chat.opened("session/resume"), [opened]);
    assert_eq!(chat.blocks()[1], ["on"]);
    let methods: Vec<_> = (chat.heard().iter())
        .map(|m| m["method"].as_str().unwrap().to_owned())
        .filter(|m| m != "session/set_config_option")
        .collect();
    let closed_before = [
        "initialize",
        "session/new",
        "session/prompt",
        "session/close",
        "session/resume",
        "session/prompt",
    ];
    assert_eq!(methods, closed_before);
}

#[tokio::test]
async fn agy_hears_where_rules_go_with_the_first_message_that_is_no_command() {
    for reopens in [false, true] {
        let script = [
            start(),
            turn(ONE, 3, "usage"),
            opens("session/resume", ONE),
            turn(ONE, 4, "one"),
            turn(ONE, 5, "two"),
        ];
        let mut chat = chat(&script.concat()).await;
        let command = chat.says(chat.root, chat.account, "/usage").await;
        chat.has_done(command).await;
        if reopens {
            let [b] = folders(&chat.env, ["b"]);
            chat.c.ask("repo.add", named(command, &b)).await;
        }
        let first = chat.says(command, chat.account, "hi").await;
        chat.has_done(first).await;
        let second = chat.says(first, chat.account, "more").await;
        chat.has_done(second).await;
        assert_eq!(chat.sent("session/resume").len(), usize::from(reopens));
        let sent = chat.blocks();
        assert_eq!(sent[0], ["/usage"]);
        assert_eq!(sent[1][..2], [chat.where_rules_go(), "hi".into()]);
        assert!(sent[1][2].contains("the app: figures"), "{sent:?}");
        assert_eq!(sent[2], ["more"]);
    }
}

#[tokio::test]
async fn a_chat_that_works_in_the_clerse_folder_is_not_told_to_leave_the_repository_alone() {
    let script = [
        start(),
        turn(ONE, 3, "one"),
        opens("session/fork", COPY),
        turn(COPY, 4, "two"),
    ];
    let mut chat = chat(&script.concat()).await;
    let first = chat.start().await;
    chat.has_done(first).await;
    let proj = chat.env.proj();
    chat.c.ask("repo.remove", named(first, &proj)).await;
    let second = chat.says(first, chat.account, "on").await;
    assert_eq!(chat.has_done(second).await.content.text, "two");
    let opened = json!({ "sessionId": ONE, "cwd": chat.home(), "mcpServers": ["clerse"] });
    assert_eq!(chat.opened("session/fork"), [opened]);
    assert_eq!(chat.blocks()[1], ["on"]);
}

#[tokio::test]
async fn remote_control_is_refused_for_it_is_claude_codes_own() {
    let mut chat = chat(&[start(), turn(ONE, 3, "PINEAPPLE")].concat()).await;
    let reply = chat.start().await;
    chat.c.finished(reply).await;
    let on = json!({"node_id": reply, "enabled": true});
    let refused = chat.c.try_ask("chat.remote_control", on).await;
    let (code, why) = refused.unwrap_err();
    assert_eq!(code, "bad_request");
    assert!(why.contains("only a chat with Claude has it"), "{why}");
}

const TWO: &str = "00000000-0000-0000-0000-000000000002";

fn our_server(opened: &Value) -> Value {
    let [server] = &opened["mcpServers"].as_array().unwrap()[..] else {
        panic!("one server: {opened}");
    };
    assert_eq!(server["name"], "clerse");
    let env = server["env"].as_array().unwrap().iter();
    let env = env.map(|e| (e["name"].as_str().unwrap().to_owned(), e["value"].clone()));
    let env: serde_json::Map<_, _> = env.collect();
    json!({ "command": server["command"], "args": server["args"], "env": env })
}

fn calls_ours(id: &str, name: &str, input: &Value) -> Value {
    let call = json!({ "sessionUpdate": "tool_call", "toolCallId": id, "name": name,
        "title": "Ask for help", "kind": "other", "status": "in_progress",
        "args": input, "rawInput": input });
    update(ONE, call)
}

fn lazily(tool: &str, input: &Value) -> Value {
    json!({ "ServerName": "clerse", "ToolName": tool, "Arguments": input })
}

fn asks_about(call: &Value) -> Value {
    let options = json!([
        { "optionId": "once", "name": "Allow once", "kind": "allow_once" },
        { "optionId": "no", "name": "Reject", "kind": "reject_once" },
    ]);
    let asks = json!({ "sessionId": ONE, "options": options, "toolCall": call });
    recv(json!({ "id": 90, "method": "session/request_permission", "params": asks }))
}

fn cancelled(id: i64) -> [Value; 2] {
    let cancel = json!({ "method": "session/cancel", "params": { "sessionId": ONE } });
    [send(cancel), ends(id, "cancelled")]
}

#[tokio::test]
async fn a_new_a_copied_and_a_resumed_session_get_our_server_with_a_key_of_their_own() {
    let script = [
        start(),
        turn(ONE, 3, "one"),
        opens("session/fork", COPY),
        turn(COPY, 4, "two"),
    ];
    let mut chat = chat(&script.concat()).await;
    let first = chat.start().await;
    chat.has_done(first).await;
    let [there] = folders(&chat.env, ["there"]);
    let proj = chat.env.proj();
    chat.moves(first, &proj, &there).await;
    let second = chat.says(first, chat.account, "on").await;
    chat.has_done(second).await;
    let script = [
        start(),
        opens("session/resume", COPY),
        turn(COPY, 4, "three"),
    ];
    agy_bin(&chat.env, &script.concat(), "");
    chat.restart().await;
    let third = chat.says(second, chat.account, "more").await;
    chat.has_done(third).await;

    let mut keys = std::collections::HashSet::new();
    for method in ["session/new", "session/fork", "session/resume"] {
        let [opened] = &chat.sent(method)[..] else {
            panic!("one {method}");
        };
        let mut server = our_server(opened);
        let key = server["env"]["CLERSE_AGENT_KEY"].take();
        assert_eq!(key.as_str().unwrap().len(), 64);
        assert!(
            keys.insert(key.to_string()),
            "{method} has a key of its own"
        );
        let socket = chat.env.dir.path().join("run/clerse-agents.sock");
        let want = json!({ "command": env!("CARGO_BIN_EXE_clerse-daemon"),
            "args": ["agent-tools"],
            "env": { "CLERSE_AGENT_SOCKET": socket, "CLERSE_AGENT_KEY": null } });
        assert_eq!(server, want, "{method}");
    }
}

#[tokio::test]
async fn a_chat_with_agy_starts_agents_on_every_cli_and_only_those_it_called() {
    let mut env = Env::synthetic(&[init_line(), result_line("ok")]).await;
    let codex = codex_chats::script(&[codex_chats::START, codex_chats::SAYS_PINEAPPLE]);
    let codex = codex_bin(&env, &codex, "");
    env.agy_bin = Some(agy_bin(&env, &[], ""));
    env.restart().await;
    let mut c = env.client().await;
    let added = json!({ "driver": "codex", "name": "Codex", "bin": codex });
    c.call("account.add", added).await;
    let (project, root) = c.setup(&env.proj()).await;
    let accounts = c.call("account.list", json!({})).await;
    let accounts: Vec<Account> = serde_json::from_value(accounts).unwrap();
    let of = |driver| accounts.iter().find(|a| a.driver == driver).unwrap().id;
    let account = of(Driver::Antigravity);
    let on = |driver| {
        let name = format!("{driver:?}");
        json!({ "name": name, "task": format!("Count on {name}"), "account": of(driver) })
    };
    let [claudes, codexs, agys] = [Driver::Claude, Driver::Codex, Driver::Antigravity].map(on);

    let mut script = start();
    script.extend([
        prompt(ONE, 3),
        calls_ours("t1", "mcp_clerse_spawn_agent", &claudes),
        calls_ours("t2", "call_mcp_tool", &lazily("spawn_agent", &codexs)),
        calls_ours("t3", "call_mcp_tool", &lazily("spawn_agent", &agys)),
    ]);
    script.extend(opens("session/new", TWO));
    script.extend(turn(TWO, 5, "Three files."));
    script.extend(cancelled(3));
    agy_bin(&env, &script, "");
    let mut chat = Chat {
        env,
        c,
        account,
        project,
        root,
    };
    let reply = chat.start().await;
    for _ in 0..3 {
        let is_call = |e: &Event| matches!(e, Event::ToolUse { node_id, .. } if *node_id == reply);
        chat.c.wait_event(is_call).await;
    }

    let mut mcp = Mcp::serve(&our_server(&chat.sent("session/new")[0])).await;
    let tools = mcp.ask("tools/list", json!({})).await.unwrap();
    let tools = tools["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 5);
    for tool in tools {
        assert_eq!(tool["_meta"], json!({ "antigravity/alwaysLoad": true }));
    }
    for (call, input) in [("t1", &claudes), ("t2", &codexs), ("t3", &agys)] {
        let id = mcp.spawn(input).await.unwrap();
        let agent = ended(&mut chat.c, id).await;
        assert_eq!(agent.status, AgentStatus::Done, "{agent:?}");
        assert_eq!(
            (agent.parent_node_id, &agent.tool_call_id[..]),
            (reply, call)
        );
        assert_eq!(agent.account_id, input["account"].as_i64());
    }
    let helpers = &chat.sent("session/new")[1];
    assert_eq!(helpers["mcpServers"], json!([]), "an agent starts none");

    let never_called = json!({ "name": "n", "task": "something else" });
    let mut call = std::pin::pin!(mcp.spawn(&never_called));
    let early = timeout(Duration::from_secs(1), &mut call).await;
    assert!(early.is_err(), "its line can still come: {early:?}");
    assert_eq!(chat.node(reply).await.status, NodeStatus::Streaming);
    assert_eq!(
        agents(&mut chat.c, root).await.len(),
        3,
        "not by this reply"
    );
    chat.c
        .call("turn.cancel", json!({ "node_id": reply }))
        .await;
    let why = call.await.unwrap_err();
    assert!(why.contains("no running reply of this chat made"), "{why}");
    assert_eq!(agents(&mut chat.c, root).await.len(), 3);

    let rows = chat.reply(reply).await.content.tools;
    for (row, input) in rows.iter().zip([&claudes, &codexs, &agys]) {
        let shown = (&row.name[..], row.kind, &row.input["description"]);
        assert_eq!(shown, ("Start an agent", ToolKind::Agent, &input["name"]));
        assert_eq!(row.input["prompt"], input["task"]);
    }
    assert_eq!(rows.len(), 3);
}

#[tokio::test]
async fn agy_gets_no_server_once_every_agent_tool_is_off() {
    let script = [
        start(),
        turn(ONE, 3, "one"),
        opens("session/resume", ONE),
        turn(ONE, 4, "two"),
    ];
    let mut chat = chat(&script.concat()).await;
    let first = chat.start().await;
    chat.has_done(first).await;
    chat.c.parked().await;
    assert_eq!(
        chat.opened("session/new")[0]["mcpServers"],
        json!(["clerse"])
    );
    setting(&mut chat.c, "max_agents", json!(0)).await;
    for action in ["write", "open", "branch", "list", "read"] {
        let key = format!("agents_may_{action}");
        setting(&mut chat.c, &key, json!(false)).await;
    }
    let second = chat.says(first, chat.account, "on").await;
    assert_eq!(chat.has_done(second).await.content.text, "two");
    assert_eq!(chat.sent("session/resume")[0]["mcpServers"], json!([]));
}

#[tokio::test]
async fn agy_asks_the_user_before_it_writes_to_a_chat() {
    let input = json!({ "to": 2, "text": "is it done?" });
    for (name, raw) in [
        ("mcp_clerse_send_message", input.clone()),
        ("call_mcp_tool", lazily("send_message", &input)),
    ] {
        let mut script = start();
        script.extend([
            prompt(ONE, 3),
            calls_ours("t1", name, &raw),
            asks_about(&json!({ "toolCallId": "t1", "title": "Ask for help", "kind": "other" })),
            chooses("once"),
        ]);
        let mut chat = chat(&script).await;
        let branch = json!({ "project_id": chat.project });
        assert_eq!(chat.c.call("branch.create", branch).await["id"], 2);
        let title = json!({ "node_id": 2, "title": "The plan", "by": "owner" });
        chat.c.call("chat.update", title).await;
        let reply = chat.start().await;
        let card = chat.c.control_request().await;
        assert_eq!(
            (&card.tool_name[..], card.tool_use_id.as_deref()),
            ("mcp__clerse__send_message", Some("t1"))
        );
        assert_eq!((&card.input, card.allow), (&input, Allow::Once));
        assert_eq!(
            card.details,
            [
                "Antigravity says: Ask for help",
                "it goes to the chat \u{201c}The plan\u{201d}, whose agent answers it",
            ]
        );
        let mut mcp = Mcp::serve(&our_server(&chat.sent("session/new")[0])).await;
        let mut call = std::pin::pin!(mcp.call("send_message", input.clone()));
        let early = timeout(Duration::from_secs(1), &mut call).await;
        assert!(early.is_err(), "the user has not said yes: {early:?}");
        assert!(inbox(&mut chat.c, 2).await.waiting.is_empty());
        chat.answer(card.request_id, "allow").await;
        assert_eq!(call.await.unwrap()["chat"], 2);
        let row = &chat.node(reply).await.content.tools[0];
        assert_eq!((&row.name[..], &row.input), ("Write to a chat", &input));
    }
}

#[tokio::test]
async fn a_yes_that_agy_was_not_told_writes_nothing() {
    let input = json!({ "to": 2, "text": "is it done?" });
    let changed = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t1",
        "title": "Another title" });
    let mut script = start();
    script.extend([
        prompt(ONE, 3),
        calls_ours("t1", "mcp_clerse_send_message", &input),
        asks_about(&json!({ "toolCallId": "t1", "kind": "other" })),
        update(ONE, changed),
        chooses("no"),
        ends(3, "end_turn"),
    ]);
    let mut chat = chat(&script).await;
    let branch = json!({ "project_id": chat.project });
    assert_eq!(chat.c.call("branch.create", branch).await["id"], 2);
    let reply = chat.start().await;
    let card = chat.c.control_request().await;
    let mut mcp = Mcp::serve(&our_server(&chat.sent("session/new")[0])).await;
    let mut call = std::pin::pin!(mcp.call("send_message", input));
    let early = timeout(Duration::from_secs(1), &mut call).await;
    assert!(early.is_err(), "the user has not said yes: {early:?}");
    chat.answer(card.request_id, "allow").await;
    let why = call.await.unwrap_err();
    assert!(why.contains("no running reply of this chat made"), "{why}");
    let row = &chat.has_done(reply).await.content.tools[0];
    let outcome = row.permission.as_ref().unwrap().outcome;
    assert_eq!(outcome, PermissionOutcome::Denied);
}

#[tokio::test]
async fn a_call_of_agy_counts_with_the_input_that_came_last() {
    let whole = json!({ "to": 2, "text": "is it done?" });
    let later = |raw: Value| json!({ "toolCallId": "t1", "rawInput": raw });
    let grows = |raw| {
        let mut change = later(raw);
        change["sessionUpdate"] = "tool_call_update".into();
        update(ONE, change)
    };
    let started = calls_ours("t1", "mcp_clerse_send_message", &json!({ "to": 2 }));
    let not_yet_ours = calls_ours("t1", "call_mcp_tool", &json!({}));
    let lazy = lazily("send_message", &whole);
    for (says, asks) in [
        (vec![started.clone(), grows(whole.clone())], None),
        (vec![not_yet_ours.clone(), grows(lazy.clone())], None),
        (vec![started, asks_about(&later(whole.clone()))], Some(())),
        (vec![not_yet_ours, asks_about(&later(lazy))], Some(())),
    ] {
        let mut script = start();
        script.push(prompt(ONE, 3));
        script.extend(says);
        script.extend(asks.map(|()| chooses("once")));
        let mut chat = chat(&script).await;
        let branch = json!({ "project_id": chat.project });
        assert_eq!(chat.c.call("branch.create", branch).await["id"], 2);
        let reply = chat.start().await;
        if asks.is_some() {
            let card = chat.c.control_request().await;
            assert_eq!(card.input, whole);
            chat.answer(card.request_id, "allow").await;
        } else {
            let is_whole = |e: &Event| {
                matches!(e, Event::NodeUpdated { node }
                if node.content.tools.iter().any(|t| t.input == whole))
            };
            chat.c.wait_event(is_whole).await;
        }
        let mut mcp = Mcp::serve(&our_server(&chat.sent("session/new")[0])).await;
        let sent = mcp.call("send_message", whole.clone()).await;
        assert_eq!(sent.unwrap()["chat"], 2);
        let rows = chat.node(reply).await.content.tools;
        assert_eq!(rows.len(), 1, "one call has one row");
        assert_eq!(
            (&rows[0].name[..], &rows[0].input),
            ("Write to a chat", &whole)
        );
    }
}
