//! An agent's own chat (ADR 0026) end to end: what it was told and does is stored and announced as
//! ordinary nodes, beside the reply that started it. The lines are shaped as in the recordings of
//! `--forward-subagent-text` (CLI 2.1.354); an agent of an agent is in no recording.

use crate::folder::add_hook;
use crate::harness::*;
use crate::spawned::{HOLD, Mcp, agents, calls, chat, chat_of, ended, spawn_line};
use clerse_protocol::{
    Agent, AgentStatus, EndReason, ErrorCode, Event, Node, NodeStatus, PermissionOutcome, Role,
    ToolKind,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

fn assistant(parent: Option<&str>, block: Value) -> String {
    json!({"type": "assistant", "parent_tool_use_id": parent,
        "message": {"model": "claude-haiku-5-5", "content": [block]}})
    .to_string()
}

fn user(parent: Option<&str>, block: Value) -> String {
    json!({"type": "user", "parent_tool_use_id": parent, "message": {"content": [block]}})
        .to_string()
}

fn call(id: &str, name: &str, input: Value) -> Value {
    json!({"type": "tool_use", "id": id, "name": name, "input": input})
}

fn result(id: &str, text: &str) -> Value {
    json!({"type": "tool_result", "tool_use_id": id, "content": text})
}

fn text(t: &str) -> Value {
    json!({"type": "text", "text": t})
}

fn agent_input(description: &str, prompt: &str) -> Value {
    json!({"description": description, "prompt": prompt, "model": "haiku"})
}

pub(crate) fn started() -> Vec<String> {
    let task = "Think about and answer: what is 12*13?";
    vec![
        init_line(),
        assistant(None, call("a", "Agent", agent_input("Compute 12*13", task))),
        json!({"type": "system", "subtype": "task_started", "task_id": "t-a", "tool_use_id": "a",
            "description": "Compute 12*13", "task_type": "local_agent"})
        .to_string(),
        user(Some("a"), text(task)),
        assistant(Some("a"), text("Let me see.")),
    ]
}

pub(crate) fn finished() -> Vec<String> {
    let inner = agent_input("Check it", "Is 12*13 156?");
    [
        assistant(Some("a"), call("a-bash", "Bash", json!({"command": "bc"}))),
        user(Some("a"), result("a-bash", "156")),
        assistant(Some("a"), call("b", "Agent", inner)),
        assistant(Some("b"), text("Yes.")),
        user(Some("a"), result("b", "Yes.")),
        assistant(Some("a"), text("156")),
        json!({"type": "system", "subtype": "task_updated", "task_id": "t-a",
            "patch": {"status": "completed"}})
        .to_string(),
        user(None, result("a", "156")),
        assistant_text_line("It is 156."),
        json!({"type": "result", "is_error": false, "result": "It is 156.", "session_id": "s",
            "total_cost_usd": 0.5,
            "model_usage_since_last_result": {"claude-haiku-5-5": {"costUSD": 0.5}}})
        .to_string(),
    ]
    .into()
}

pub(crate) async fn line_where(c: &mut Client, is: impl Fn(&Value) -> bool) -> Value {
    loop {
        let line = tokio::time::timeout(Duration::from_secs(30), c.lines.next_line()).await;
        let line = line.expect("an event in time").unwrap().unwrap();
        let v = serde_json::from_str(&line).unwrap();
        if is(&v) {
            return v;
        }
    }
}

pub(crate) async fn told_of_agents(c: &mut Client) -> BTreeMap<i64, BTreeSet<String>> {
    let (mut agent_of, mut told) = (BTreeMap::new(), BTreeMap::<_, BTreeSet<_>>::new());
    let mut ended = false;
    loop {
        let v = line_where(c, |v| v["event"].is_string()).await;
        let kind = v["event"].as_str().unwrap();
        let node = &v["node"];
        if let Some(agent) = node["content"]["agent_id"].as_i64() {
            agent_of.insert(node["id"].as_i64().unwrap(), agent);
        }
        let about = [&v["node_id"], &node["id"], &v["shell"]["parent_node_id"]];
        let about = about.into_iter().find_map(Value::as_i64);
        let agent = about.and_then(|id| agent_of.get(&id)).copied();
        assert_eq!(v["from_agent"].as_i64(), agent, "whose event is it: {v}");
        if let Some(agent) = agent {
            told.entry(agent).or_default().insert(kind.to_owned());
        }
        if ended && kind == "node_updated" {
            return told;
        }
        ended |= kind == "result";
    }
}

#[tokio::test]
async fn every_event_of_an_agents_own_reply_names_the_agent() {
    let env = Env::synthetic(&[started(), finished()].concat()).await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    c.start(root, "go").await.unwrap();
    let told = told_of_agents(&mut c).await;
    let [outer, inner] = &agents(&mut c, root).await[..] else {
        panic!("two agents: {told:?}")
    };
    let all = ["assistant_delta", "node_created", "node_updated"];
    let calls = ["tool_result", "tool_use"];
    let want = [
        (outer.id, [&all[..], &calls].concat()),
        (inner.id, all.to_vec()),
    ];
    let want = want.map(|(id, kinds)| (id, kinds.into_iter().map(str::to_owned).collect()));
    assert_eq!(told, BTreeMap::from(want));
}

#[tokio::test]
async fn an_agents_reply_that_the_user_hides_names_the_agent() {
    let env = Env::synthetic(&[started(), finished()].concat()).await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "go").await;
    let agent = agents(&mut c, reply).await.remove(0);
    let hide = json!({"id": 900, "method": "reply.update",
        "params": {"node_id": agent.reply_node_id, "hidden": true}});
    let sent = c.wr.write_all(format!("{hide}\n").as_bytes()).await;
    sent.unwrap();
    let hidden = |v: &Value| v["event"] == "node_updated" && v["node"]["content"]["hidden"] == true;
    let told = line_where(&mut c, hidden).await;
    assert_eq!(told["node"]["id"].as_i64(), agent.reply_node_id);
    assert_eq!(told["from_agent"].as_i64(), Some(agent.id), "{told}");
}

#[tokio::test]
async fn an_agents_run_is_a_chat_of_its_own_beside_the_reply() {
    let env = Env::synthetic(&[started(), finished()].concat()).await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let sent = json!({"node_id": root, "prompt": "go"});
    let sent = c.call("turn.send", sent).await;
    let reply = sent["assistant_node"]["id"].as_i64().unwrap();

    let (mut made, mut words) = (vec![], String::new());
    loop {
        match c.wait_event(|_| true).await {
            Event::NodeCreated { node } if node.content.agent_id.is_some() => made.push(node.id),
            Event::AssistantDelta { node_id, text, .. } if made.get(1) == Some(&node_id) => {
                words.push_str(&text);
            }
            Event::Result { .. } => break,
            _ => {}
        }
    }
    assert!(env.argv(0).contains("--forward-subagent-text"));
    let wrote = "Let me see.\n\n156";
    assert_eq!(words, wrote);

    let list = agents(&mut c, reply).await;
    let [a, b] = &list[..] else {
        panic!("{list:?}")
    };
    let [task, run] = chat_of(&mut c, a.id).await;
    assert_eq!([task.id, run.id], made[..2]);
    assert_eq!((a.child_node_id, a.parent_node_id), (Some(task.id), reply));
    assert_eq!(a.reply_node_id, Some(run.id), "whose words the deltas were");
    assert_eq!((task.role, task.parent_id), (Role::User, None));
    assert_eq!(task.content.text, "Think about and answer: what is 12*13?");
    assert_eq!((run.role, run.status), (Role::Assistant, NodeStatus::Done));
    assert_eq!(run.content.text, wrote);
    assert_eq!(run.content.end, Some(EndReason::Completed));
    assert_eq!(run.content.model.as_deref(), Some("claude-haiku-5-5"));
    let tools: Vec<_> = (run.content.tools.iter())
        .map(|t| (t.kind, t.result.as_deref()))
        .collect();
    let want = [
        (ToolKind::Command, Some("156")),
        (ToolKind::Agent, Some("Yes.")),
    ];
    assert_eq!(tools, want);

    assert_eq!((b.parent_node_id, b.chat_id), (run.id, root));
    assert_eq!(b.status, AgentStatus::Done);
    assert_eq!(agents(&mut c, run.id).await, list);
    let [task, run] = chat_of(&mut c, b.id).await;
    assert_eq!(task.content.text, "Is 12*13 156?");
    assert_eq!(run.content.text, "Yes.");

    let nodes = c.nodes(pid).await;
    assert_eq!(
        nodes.iter().map(|n| n.id).collect::<Vec<_>>(),
        [root, reply]
    );
    let c1 = &nodes[1].content;
    assert_eq!((c1.text.as_str(), c1.tools.len()), ("It is 156.", 1));
    assert_eq!((c1.cost_usd, run.content.cost_usd), (Some(0.5), None));
    let days = json!({"days": 1, "tz_offset_min": 0});
    let cost = c.call("usage.cost", days).await;
    assert_eq!(cost["by_chat"][0]["usd"], 0.5);
    assert_eq!(cost["turns_without_cost"], 0);

    let missing = c.try_call("agent.nodes", json!({"agent_id": 999})).await;
    assert_eq!(missing.unwrap_err().0, wire_code(ErrorCode::NotFound));
}

#[tokio::test]
async fn a_retry_starts_agents_of_its_own_and_the_replaced_ones_keep_their_chats() {
    let env = Env::synthetic(&[started(), finished()].concat()).await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "go").await;
    let first = agents(&mut c, reply).await.remove(0);
    let before = chat_of(&mut c, first.id).await;

    let again = c.call("turn.resend", json!({"node_id": root})).await;
    let again = again["assistant_node"]["id"].as_i64().unwrap();
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == again))
        .await;
    let list = agents(&mut c, again).await;
    assert_eq!(list.len(), 4, "both attempts' and those they started");
    assert_eq!(list[0].id, first.id);
    assert_eq!(chat_of(&mut c, first.id).await, before);
    let second = chat_of(&mut c, list[2].id).await;
    assert_ne!(second[0].id, before[0].id);
    assert_eq!(second[1].content.text, before[1].content.text);
}

#[tokio::test]
async fn a_cleared_chats_agents_keep_their_chats() {
    let env = Env::synthetic(&[started(), finished()].concat()).await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "go").await;
    let list = agents(&mut c, reply).await;
    let (a, b) = (
        chat_of(&mut c, list[0].id).await,
        chat_of(&mut c, list[1].id).await,
    );
    c.call("chat.clear", json!({"node_id": reply})).await;
    assert_eq!(agents(&mut c, reply).await, list);
    assert_eq!(chat_of(&mut c, list[0].id).await, a);
    assert_eq!(chat_of(&mut c, list[1].id).await, b);
}

#[tokio::test]
async fn an_agents_chat_takes_no_prompt_for_later() {
    let env = Env::synthetic(&[started(), finished()].concat()).await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "go").await;
    let agent = agents(&mut c, reply).await.remove(0);
    for node in chat_of(&mut c, agent.id).await {
        let params = json!({"node_id": node.id, "text": "and now?"});
        let (code, why) = c.try_ask("inbox.save", params).await.unwrap_err();
        assert_eq!(code, "bad_request");
        assert!(why.contains("belongs to an agent"), "{why}");
    }
    let saved = c.ask("inbox.list_saved", json!({"project_id": pid})).await;
    assert_eq!(saved, json!([]));
}

#[tokio::test]
async fn an_agents_chat_takes_no_orders() {
    let env = Env::synthetic(&[started(), finished()].concat()).await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "go").await;
    let agent = agents(&mut c, reply).await.remove(0);
    let before = chat_of(&mut c, agent.id).await;
    let [task, run] = [before[0].id, before[1].id];

    for (method, params) in [
        ("chat.set_mode", json!({"node_id": run, "mode": "bypass"})),
        (
            "chat.remote_control",
            json!({"node_id": run, "enabled": true}),
        ),
        ("turn.send", json!({"node_id": run, "prompt": "and now?"})),
        ("turn.resend", json!({"node_id": task})),
        ("turn.resend", json!({"node_id": task, "prompt": "again"})),
        ("turn.restore", json!({"node_id": task})),
        (
            "branch.create",
            json!({"project_id": pid, "parent_id": run}),
        ),
        (
            "branch.create",
            json!({"project_id": pid, "message_id": task}),
        ),
        ("aside.ask", json!({"node_id": run, "prompt": "why?"})),
        ("chat.clear", json!({"node_id": run})),
        (
            "chat.update",
            json!({"node_id": task, "by": "owner", "title": "Mine"}),
        ),
        ("chat.canvas", json!({"node_id": task, "off_canvas": true})),
        ("chat.describe", json!({"node_id": run})),
        ("node.delete", json!({"node_id": run})),
    ] {
        let refused = c.try_call(method, params).await;
        let want = (
            "bad_request",
            "this chat belongs to an agent: it cannot be changed",
        );
        let (code, why) = refused.expect_err(method);
        assert_eq!((code.as_str(), why.as_str()), want, "{method}");
    }
    let mode = c.call("chat.get_mode", json!({"node_id": run})).await;
    assert_eq!(mode["mode"], "auto");
    assert_eq!(chat_of(&mut c, agent.id).await, before);
    c.call("turn.cancel", json!({"node_id": run})).await;
}

async fn running() -> (Env, Client, i64) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.ndjson");
    std::fs::write(&path, started().join("\n")).unwrap();
    let env = Env::build(dir, path.to_str().unwrap(), "FAKE_CLAUDE_HOLD=1").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let sent = c.start(root, "go").await.unwrap();
    let reply = sent["assistant_node"]["id"].as_i64().unwrap();
    c.wait_event(|e| matches!(e, Event::AssistantDelta { text, .. } if text == "Let me see."))
        .await;
    (env, c, reply)
}

#[tokio::test]
async fn a_stopped_turn_stops_its_agents_and_keeps_what_they_said() {
    let (_env, mut c, reply) = running().await;
    let agent = agents(&mut c, reply).await.remove(0);
    let [_, run] = chat_of(&mut c, agent.id).await;
    assert_eq!(run.status, NodeStatus::Streaming);

    c.call("turn.cancel", json!({"node_id": reply})).await;
    let ended = c
        .wait_event(|e| match e {
            Event::NodeUpdated { node } => node.status == NodeStatus::Error,
            _ => false,
        })
        .await;
    let [_, run] = chat_of(&mut c, agent.id).await;
    assert_eq!(ended, Event::NodeUpdated { node: run.clone() });
    assert_eq!(run.content.end, Some(EndReason::Cancelled));
    assert_eq!(run.content.text, "Let me see.");
    let agent = agents(&mut c, reply).await.remove(0);
    assert_eq!(agent.status, AgentStatus::Stopped);
}

#[tokio::test]
async fn a_daemon_restart_ends_a_running_agents_chat_and_keeps_it() {
    let (mut env, c, reply) = running().await;
    drop(c);
    env.restart().await;
    let mut c = env.client().await;
    let agent = agents(&mut c, reply).await.remove(0);
    assert_eq!(agent.status, AgentStatus::Stopped);
    let [_, run] = chat_of(&mut c, agent.id).await;
    assert_eq!(run.status, NodeStatus::Error);
    assert_eq!(run.content.end, Some(EndReason::DaemonRestarted));
    assert_eq!(run.content.text, "Let me see.");
    assert!(run.content.error.is_some());
}

fn recorded(name: &str) -> Vec<String> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../dev/fixtures/claude");
    let text = std::fs::read_to_string(format!("{dir}/{name}.ndjson")).unwrap();
    text.lines().map(str::to_owned).collect()
}

#[tokio::test]
async fn a_recorded_agent_of_an_agent_has_its_own_chat() {
    let env = Env::new("agent_nested").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "go").await;
    let list = agents(&mut c, reply).await;
    let [outer, inner] = &list[..] else {
        panic!("{list:?}")
    };
    assert_eq!([outer.status, inner.status], [AgentStatus::Done; 2]);
    let [_, run] = chat_of(&mut c, outer.id).await;
    assert_eq!((inner.parent_node_id, inner.chat_id), (run.id, root));
    let starters = [outer.parent_agent_id, inner.parent_agent_id];
    assert_eq!(starters, [None, Some(outer.id)]);
    let answers = [outer.answer.as_deref(), inner.answer.as_deref()];
    assert_eq!(answers, [Some("156"); 2]);
    let report = "156\n\nAnswered by the haiku subagent";
    assert!(run.content.text.starts_with(report), "{run:?}");
    let tools: Vec<_> = run.content.tools.iter().map(|t| t.kind).collect();
    assert_eq!(tools, [ToolKind::Agent]);
    assert_eq!(run.content.thinking.len(), 2);
    let [task, run] = chat_of(&mut c, inner.id).await;
    assert_eq!(task.content.text, "What is 12*13? Answer with the number.");
    assert_eq!(
        (run.content.text.as_str(), run.status),
        ("156", NodeStatus::Done)
    );
    assert!(run.content.tools.is_empty());
}

pub(crate) async fn in_background(after: &[String]) -> (Env, Client, i64) {
    in_background_then(after, None).await
}

async fn in_background_then(after: &[String], later: Option<&str>) -> (Env, Client, i64) {
    let lines = recorded("agent_background");
    let over = lines.iter().position(|l| l.contains(r#""type":"result""#));
    plays(&lines[..=over.unwrap()], after, later).await
}

async fn plays(turn: &[String], after: &[String], later: Option<&str>) -> (Env, Client, i64) {
    let said = turn.join("\n");
    let dir = tempfile::tempdir().unwrap();
    let (turn, idle) = (
        dir.path().join("turn.ndjson"),
        dir.path().join("idle.ndjson"),
    );
    std::fs::write(&turn, said).unwrap();
    std::fs::write(&idle, after.join("\n")).unwrap();
    let mut extra = format!("FAKE_CLAUDE_IDLE_FIXTURE='{}'", idle.display());
    if let Some(later) = later {
        let path = dir.path().join("later.ndjson");
        std::fs::write(&path, later).unwrap();
        let path = path.display();
        extra += &format!(" FAKE_CLAUDE_HOLD=1 FAKE_CLAUDE_LATER_FIXTURE='{path}'");
    }
    let env = Env::build(dir, turn.to_str().unwrap(), &extra).await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "go").await;
    (env, c, reply)
}

#[tokio::test]
async fn an_agent_in_the_background_goes_on_after_its_turn_and_ends_with_its_answer() {
    let lines = recorded("agent_background");
    let over = lines.iter().position(|l| l.contains(r#""type":"result""#));
    let (_env, mut c, reply) = in_background(&lines[over.unwrap() + 1..]).await;
    let agent = agents(&mut c, reply).await.remove(0);
    assert_eq!((agent.status, agent.ended_at), (AgentStatus::Running, None));
    assert_eq!(agent.answer, None);
    let [_, run] = chat_of(&mut c, agent.id).await;
    assert_eq!(run.status, NodeStatus::Streaming);

    c.wait_event(|e| matches!(e, Event::AgentUpdated { agent } if agent.ended_at.is_some()))
        .await;
    let agent = agents(&mut c, reply).await.remove(0);
    assert_eq!(agent.status, AgentStatus::Done);
    assert_eq!(agent.answer.as_deref(), Some("DONE"));
    let [_, run] = chat_of(&mut c, agent.id).await;
    assert_eq!(
        (run.content.text.as_str(), run.status),
        ("DONE", NodeStatus::Done)
    );
    let [tool] = &run.content.tools[..] else {
        panic!("{run:?}")
    };
    let slept = Some("(Bash completed with no output)");
    assert_eq!(
        (tool.name.as_str(), tool.result.as_deref()),
        ("Bash", slept)
    );
}

#[tokio::test]
async fn an_agent_in_the_background_keeps_its_process_and_is_stopped_with_it() {
    let (env, mut c, reply) = in_background(&[]).await;
    let agent = agents(&mut c, reply).await.remove(0);
    assert_eq!(agent.status, AgentStatus::Running);
    setting(&mut c, "live_memory_mb", json!(0)).await;
    let v = c.call("daemon.version", json!({})).await;
    let counts = ["turns", "shells", "agents"].map(|k| v[k].as_u64());
    assert_eq!(counts, [Some(0), Some(0), Some(1)]);
    let refused = c.try_call("daemon.stop", json!({})).await;
    assert_eq!(refused.unwrap_err().0, "busy");
    let agent = agents(&mut c, reply).await.remove(0);
    assert_eq!(agent.status, AgentStatus::Running);

    let log = env.log();
    let pid = log.lines().find_map(|l| l.strip_prefix("pid ")).unwrap();
    let killed = std::process::Command::new("kill")
        .args(["-9", pid])
        .status();
    assert!(killed.unwrap().success());
    c.wait_event(|e| matches!(e, Event::AgentUpdated { agent } if agent.ended_at.is_some()))
        .await;
    let agent = agents(&mut c, reply).await.remove(0);
    assert_eq!(agent.status, AgentStatus::Stopped);
    let [_, run] = chat_of(&mut c, agent.id).await;
    assert_eq!(run.content.end, Some(EndReason::Cancelled));
    c.call("daemon.stop", json!({})).await;
}

pub(crate) fn background_agent() -> String {
    let started = recorded("agent_background")
        .into_iter()
        .find(|l| l.contains(r#""subtype":"task_started""#));
    let line: Value = serde_json::from_str(&started.unwrap()).unwrap();
    line["task_id"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn an_agent_that_asks_after_its_turn_reaches_the_user_and_gets_the_answer() {
    let ask = json!({"type": "control_request", "request_id": "late", "request": {
        "subtype": "can_use_tool", "tool_name": "Bash", "tool_use_id": "toolu_late",
        "agent_id": background_agent(), "input": {"command": "ls"}}});
    let (env, mut c, reply) = in_background(&[ask.to_string()]).await;
    let card = c.control_request().await;
    let agent = agents(&mut c, reply).await.remove(0);
    assert_eq!((card.agent_id, card.node_id), (Some(agent.id), reply));
    let answer = json!({"request_id": card.request_id, "decision": "allow"});
    c.call("permission.respond", answer).await;
    c.start(reply, "next").await.unwrap();
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id != reply))
        .await;
    let log = env.log();
    assert_eq!(log.matches("argv ").count(), 1, "{log}");
    let said = log.lines().filter(|l| l.contains(r#""request_id":"late""#));
    let said: Vec<_> = said.collect();
    assert_eq!(said.len(), 1, "{log}");
    assert!(said[0].contains(r#""behavior":"allow""#));
}

#[tokio::test]
async fn an_agent_of_a_background_agent_asks_in_its_own_name_after_the_turn() {
    let lines = recorded("agent_nested_ask");
    let at = |what: &str| lines.iter().position(|l| l.contains(what)).unwrap();
    let (over, ask) = (at(r#""type":"result""#), at(r#""type":"control_request""#));
    assert!(over < ask);
    let (env, mut c, reply) = plays(&lines[..=over], &lines[over + 1..=ask], None).await;
    let card = c.control_request().await;
    let [outer, inner]: [Agent; 2] = agents(&mut c, reply).await.try_into().unwrap();
    assert_eq!(inner.description, "Touch c.txt and report");
    assert_eq!(inner.parent_agent_id, Some(outer.id));
    assert_eq!((card.agent_id, card.node_id), (Some(inner.id), reply));
    let [_, run] = chat_of(&mut c, inner.id).await;
    let outcome = |run: &Node| run.content.tools[0].permission.as_ref().unwrap().outcome;
    assert_eq!(outcome(&run), PermissionOutcome::Pending);

    let answer = json!({"request_id": card.request_id, "decision": "allow"});
    c.call("permission.respond", answer).await;
    let id = format!(r#""request_id":"{}""#, request_id(&lines[ask]));
    let mut said = String::new();
    for _ in 0..250 {
        said = (env.log().lines().filter(|l| l.contains(&id))).collect();
        if !said.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(said.contains(r#""behavior":"allow""#), "{said}");
    let [_, run] = chat_of(&mut c, inner.id).await;
    assert_eq!(outcome(&run), PermissionOutcome::Allowed);
}

fn request_id(line: &str) -> String {
    let line: Value = serde_json::from_str(line).unwrap();
    line["request_id"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn a_stop_ends_an_agent_that_asks_and_a_yes_after_it_is_no_yes() {
    let started = recorded("agent_background")
        .into_iter()
        .find(|l| l.contains(r#""subtype":"task_started""#));
    let started: Value = serde_json::from_str(&started.unwrap()).unwrap();
    let bash = call("toolu_late", "Bash", json!({"command": "ls"}));
    let ask = json!({"type": "control_request", "request_id": "late", "request": {
        "subtype": "can_use_tool", "tool_name": "Bash", "tool_use_id": "toolu_late",
        "agent_id": background_agent(), "input": {"command": "ls"}}});
    let asks = [
        assistant(started["tool_use_id"].as_str(), bash),
        ask.to_string(),
    ];
    let later = [init_line(), assistant(None, text("Well."))].join("\n");
    let (env, mut c, reply) = in_background_then(&asks, Some(&later)).await;
    let card = c.control_request().await;
    let next = c.start(reply, "next").await.unwrap()["assistant_node"]["id"]
        .as_i64()
        .unwrap();
    c.wait_event(|e| matches!(e, Event::AssistantDelta { node_id, .. } if *node_id == next))
        .await;
    c.call("turn.cancel", json!({"node_id": next})).await;
    assert_eq!(c.resolved().await, (false, "no longer asked".into()));
    let yes = json!({"request_id": card.request_id, "decision": "allow"});
    assert!(c.try_call("permission.respond", yes).await.is_err());
    c.finished(next).await;

    let agent = agents(&mut c, reply).await.remove(0);
    assert_eq!(agent.status, AgentStatus::Stopped);
    let [_, run] = chat_of(&mut c, agent.id).await;
    let tool = (run.content.tools.iter()).find(|t| t.id == "toolu_late");
    let outcome = tool.unwrap().permission.as_ref().unwrap().outcome;
    assert_eq!(outcome, PermissionOutcome::Cancelled);
    let log = env.log();
    assert_eq!(log.matches(r#""subtype":"interrupt""#).count(), 1, "{log}");
    assert!(!log.contains(r#""behavior""#), "{log}");
    let more = c.start(next, "more").await.unwrap()["assistant_node"]["id"].as_i64();
    c.wait_event(|e| matches!(e, Event::AssistantDelta { node_id, .. } if Some(*node_id) == more))
        .await;
    assert_eq!(env.log().matches("argv ").count(), 1, "in the same process");
}

#[tokio::test]
async fn a_message_right_after_a_stop_is_answered_while_the_agents_end() {
    let (env, mut c, reply) = in_background(&[]).await;
    let sent = c
        .burst(&[
            ("turn.cancel", json!({"node_id": reply})),
            ("turn.send", json!({"node_id": reply, "prompt": "next"})),
        ])
        .await;
    let next = sent[1]["assistant_node"]["id"].as_i64().unwrap();
    let ended = c.finished(next).await;
    assert!(matches!(ended, Event::Result { .. }), "{ended:?}");
    let mut agent = agents(&mut c, reply).await.remove(0);
    for _ in 0..500 {
        if agent.status != AgentStatus::Running {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
        agent = agents(&mut c, reply).await.remove(0);
    }
    assert_eq!(agent.status, AgentStatus::Stopped, "{}", env.log());
    assert_eq!(env.log().matches(r#""subtype":"interrupt""#).count(), 1);
}

#[tokio::test]
async fn a_yes_that_an_agent_after_its_turn_never_got_is_not_stored_as_one() {
    let lines = recorded("agent_background");
    let over = lines.iter().position(|l| l.contains(r#""type":"result""#));
    let env = Env::synthetic(&lines[..=over.unwrap()]).await;
    let dir = env.dir.path();
    let started: Value = (lines
        .iter()
        .find(|l| l.contains(r#""subtype":"task_started""#)))
    .map(|l| serde_json::from_str(l).unwrap())
    .unwrap();
    let context = json!({"type": "control_response", "response": {
        "subtype": "success", "request_id": "clerse-ctx-1", "response": {}}});
    let agent_call = started["tool_use_id"].as_str();
    let bash = call("toolu_late", "Bash", json!({"command": "ls"}));
    let ask = json!({"type": "control_request", "request_id": "late", "request": {
        "subtype": "can_use_tool", "tool_name": "Bash", "tool_use_id": "toolu_late",
        "agent_id": background_agent(), "input": {"command": "ls"}}});
    let late = format!("{context}\n{}\n{ask}\n", assistant(agent_call, bash));
    std::fs::write(dir.join("late.ndjson"), late).unwrap();
    let script = format!(
        "#!/bin/sh\ncd '{}'\nread -r prompt\ncat fixture.ndjson\necho\nread -r context\n\
         exec 0<&-\ncat late.ndjson\nwhile [ ! -e over ]; do sleep 0.02; done\n",
        dir.display()
    );
    std::fs::write(dir.join("claude.sh"), script).unwrap();
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let reply = c.start(root, "go").await.unwrap()["assistant_node"]["id"]
        .as_i64()
        .unwrap();
    let card = c.control_request().await;
    assert_eq!(card.node_id, reply);
    assert_eq!(c.nodes(card.project_id).await[1].status, NodeStatus::Done);
    let answer = json!({"request_id": card.request_id, "decision": "allow"});
    c.call("permission.respond", answer).await;
    assert_eq!(c.resolved().await, (true, "allowed".into()));
    let (allowed, why) = c.resolved().await;
    assert!(!allowed && why.contains("takes no more answers"), "{why}");

    let inbox = c.call("inbox.list", json!({})).await;
    assert_eq!(inbox, json!({ "pending": [] }));
    assert_eq!(crate::harness::decided_in_log(&env), []);
    std::fs::write(dir.join("over"), "").unwrap();
    c.wait_event(|e| matches!(e, Event::AgentUpdated { agent } if agent.ended_at.is_some()))
        .await;
    let agent = agents(&mut c, reply).await.remove(0);
    let [_, run] = chat_of(&mut c, agent.id).await;
    let tool = (run.content.tools.iter()).find(|t| t.id == "toolu_late");
    let outcome = tool.unwrap().permission.as_ref().unwrap().outcome;
    assert_eq!(outcome, PermissionOutcome::Cancelled);
}

#[tokio::test]
async fn a_stop_at_an_agents_own_message_ends_that_agent_alone() {
    for asks_folder in [false, true] {
        let task = |name: &str| json!({"name": name, "task": "t"});
        let lines = [
            init_line(),
            spawn_line("c0", task("one")),
            spawn_line("c1", task("two")),
        ];
        let env = chat(&lines, HOLD).await;
        let mut c = env.client().await;
        let (_, root) = c.setup(&env.proj()).await;
        let reply = calls(&mut c, root, "go", 2).await;
        if asks_folder {
            add_hook(&env.proj());
        }
        let mut mcp = Mcp::start(&env.argv(0)).await;
        let one = mcp.spawn(&task("one")).await.unwrap();
        let two = mcp.spawn(&task("two")).await.unwrap();
        let listed = agents(&mut c, root).await;
        assert_eq!(listed[0].asks_folder, asks_folder);
        let stop = json!({"node_id": listed[0].child_node_id.unwrap()});

        c.call("turn.cancel", stop.clone()).await;
        assert_eq!(ended(&mut c, one).await.status, AgentStatus::Stopped);
        c.call("turn.cancel", stop).await;

        let now = agents(&mut c, root).await;
        let status: Vec<_> = now.iter().map(|a| (a.id, a.status)).collect();
        assert_eq!(
            status,
            [(one, AgentStatus::Stopped), (two, AgentStatus::Running)]
        );
        let work = c.call("daemon.version", json!({})).await;
        assert_eq!((&work["turns"], &work["agents"]), (&json!(1), &json!(1)));
        let said = mcp.call("agent_result", json!({"agents": [one]})).await;
        assert_eq!(said.unwrap()["agents"][0]["status"], "stopped");
        c.call("turn.cancel", json!({"node_id": reply})).await;
        assert_eq!(ended(&mut c, two).await.status, AgentStatus::Stopped);
    }
}
