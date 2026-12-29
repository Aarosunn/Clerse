//! Agents a chat starts on any account (`spawn_agent`, ADR 0031), end to end. The fake `claude` of the
//! chat prints the call; the test is that CLI's MCP client: it starts the relay from the chat's own
//! command line, as Claude does.

use crate::agents::{line_where, told_of_agents};
use crate::harness::*;
use crate::own_turns::{agent_says, call, end, end_as, started};
use crate::rough::ended as process_ended;
use clerse_protocol::{
    Account, Agent, AgentStatus, Allow, EndReason, Event, Node, NodeStatus, PermissionMode,
    ToolKind,
};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(30);
pub(crate) const HOLD: &str = "FAKE_CLAUDE_HOLD=1";

pub(crate) fn spawn_line(id: &str, input: Value) -> String {
    json!({"type": "assistant", "parent_tool_use_id": null, "message": {
        "model": "claude-haiku-5-5",
        "content": [{"type": "tool_use", "id": id, "name": "mcp__clerse__spawn_agent", "input": input}]}})
    .to_string()
}

fn cost_line(text: &str, usd: f64) -> String {
    json!({"type": "result", "is_error": false, "result": text, "session_id": "s",
        "total_cost_usd": usd, "model_usage_since_last_result": {"m": {"costUSD": usd}}})
    .to_string()
}

pub(crate) async fn chat(lines: &[String], extra: &str) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.ndjson");
    std::fs::write(&path, lines.join("\n")).unwrap();
    Env::build(dir, path.to_str().unwrap(), extra).await
}

pub(crate) async fn second_account(
    env: &Env,
    c: &mut Client,
    lines: &[String],
    extra: &str,
) -> i64 {
    let d = env.dir.path();
    let (bin, fixture) = (d.join("second.sh"), d.join("second.ndjson"));
    std::fs::write(&fixture, lines.join("\n")).unwrap();
    let script = format!(
        "#!/bin/sh\nFAKE_CLAUDE_LOG='{}' FAKE_CLAUDE_FIXTURE='{}' {extra} exec '{}' \"$@\"\n",
        d.join("second.log").display(),
        fixture.display(),
        env!("CARGO_BIN_EXE_clerse-fake-claude"),
    );
    std::fs::write(&bin, script).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let add = json!({"driver": "claude", "name": "Second", "bin": bin,
        "config_dir": d.join("claude-2")});
    let a: Account = serde_json::from_value(c.call("account.add", add).await).unwrap();
    a.id
}

fn log_of(env: &Env, what: &str) -> Vec<String> {
    let log = std::fs::read_to_string(env.dir.path().join("second.log")).unwrap_or_default();
    (log.lines().filter_map(|l| l.strip_prefix(what)))
        .map(str::to_owned)
        .collect()
}

pub(crate) async fn until(what: &str, is: impl Fn() -> bool) {
    let wait = async {
        while !is() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    timeout(LIMIT, wait).await.expect(what);
}

async fn all_gone(env: &Env) {
    let pids = log_of(env, "pid ");
    assert_eq!(pids.len(), 1);
    until("its process ends", || pids.iter().all(process_ended)).await;
}

pub(crate) struct Mcp {
    _relay: Child,
    stdin: ChildStdin,
    stdout: Lines<BufReader<ChildStdout>>,
}

impl Mcp {
    pub(crate) async fn start(argv: &str) -> Mcp {
        let (_, config) = argv.split_once("--mcp-config ").expect("it has the tools");
        let config: Value = serde_json::from_str(config).unwrap();
        Self::serve(&config["mcpServers"]["clerse"]).await
    }

    pub(crate) async fn serve(server: &Value) -> Mcp {
        let args = server["args"].as_array().unwrap();
        let env = server["env"].as_object().unwrap();
        let mut relay = Command::new(server["command"].as_str().unwrap())
            .args(args.iter().map(|a| a.as_str().unwrap()))
            .envs(env.iter().map(|(k, v)| (k, v.as_str().unwrap())))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let (stdin, stdout) = (relay.stdin.take().unwrap(), relay.stdout.take().unwrap());
        let mut mcp = Mcp {
            _relay: relay,
            stdin,
            stdout: BufReader::new(stdout).lines(),
        };
        let hello = json!({"protocolVersion": "2025-06-18", "capabilities": {}});
        mcp.ask("initialize", hello).await.expect("its key is good");
        mcp
    }

    async fn ask(&mut self, method: &str, params: Value) -> Option<Value> {
        let line = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let line = format!("{line}\n");
        self.stdin.write_all(line.as_bytes()).await.ok()?;
        let said = timeout(LIMIT, self.stdout.next_line()).await.unwrap();
        let said: Value = serde_json::from_str(&said.unwrap()?).unwrap();
        Some(said["result"].clone())
    }

    pub(crate) async fn call(&mut self, tool: &str, input: Value) -> Result<Value, String> {
        let params = json!({"name": tool, "arguments": input});
        let said = (self.ask("tools/call", params).await).ok_or("closed")?;
        let text = said["content"][0]["text"].as_str().unwrap().to_owned();
        match said["isError"].as_bool() {
            Some(true) => Err(text),
            _ => Ok(serde_json::from_str(&text).unwrap()),
        }
    }

    pub(crate) async fn spawn(&mut self, input: &Value) -> Result<i64, String> {
        let said = self.call("spawn_agent", input.clone()).await?;
        assert_eq!(said["status"], "running");
        Ok(said["agent"].as_i64().unwrap())
    }
}

pub(crate) async fn calls(c: &mut Client, node: i64, prompt: &str, calls: usize) -> i64 {
    let sent = c.start(node, prompt).await.unwrap();
    let reply = sent["assistant_node"]["id"].as_i64().unwrap();
    for _ in 0..calls {
        c.wait_event(|e| matches!(e, Event::ToolUse { node_id, .. } if *node_id == reply))
            .await;
    }
    reply
}

pub(crate) async fn ended(c: &mut Client, id: i64) -> Agent {
    let over = |a: &Agent| a.id == id && a.status != AgentStatus::Running;
    match (c.wait_event(|e| matches!(e, Event::AgentUpdated { agent } if over(agent)))).await {
        Event::AgentUpdated { agent } => agent,
        _ => unreachable!(),
    }
}

pub(crate) async fn works(c: &mut Client, id: i64) {
    let works = |a: &Agent| a.id == id && a.tool_call_count == 1;
    c.wait_event(|e| matches!(e, Event::AgentUpdated { agent } if works(agent)))
        .await;
}

pub(crate) async fn agents(c: &mut Client, node: i64) -> Vec<Agent> {
    serde_json::from_value(c.call("agent.list", json!({"node_id": node})).await).unwrap()
}

pub(crate) async fn chat_of(c: &mut Client, id: i64) -> [Node; 2] {
    let nodes = c.call("agent.nodes", json!({"agent_id": id})).await;
    let nodes: Vec<Node> = serde_json::from_value(nodes).unwrap();
    nodes.try_into().expect("a task and a reply")
}

fn count_files(account: i64) -> Value {
    json!({"name": "Count files", "task": "How many files are here?", "account": account,
        "model": "opus", "effort": "low"})
}

pub(crate) fn bash_line() -> String {
    json!({"type": "assistant", "parent_tool_use_id": null, "message": {
        "model": "claude-opus-5-5",
        "content": [{"type": "tool_use", "id": "b", "name": "Bash", "input": {"command": "ls"}}]}})
    .to_string()
}

#[tokio::test]
async fn every_event_of_an_agent_the_daemon_runs_names_the_agent() {
    let input = count_files(2);
    let env = chat(&[init_line(), spawn_line("t1", input.clone())], HOLD).await;
    let mut c = env.client().await;
    let child = [
        init_line(),
        assistant_text_line("Let me look."),
        bash_line(),
        started("s1", "b", "local_bash"),
        tool_result_line("b"),
        cost_line("Three files.", 0.25),
    ];
    second_account(&env, &mut c, &child, "").await;
    let (_, root) = c.setup(&env.proj()).await;
    calls(&mut c, root, "go", 1).await;
    let mut mcp = Mcp::start(&env.argv(0)).await;
    let id = mcp.spawn(&input).await.unwrap();
    let told = told_of_agents(&mut c).await;
    let kinds: Vec<_> = told[&id].iter().map(String::as_str).collect();
    let want = [
        "assistant_delta",
        "node_created",
        "node_updated",
        "result",
        "shell_updated",
        "tool_result",
        "tool_use",
    ];
    assert_eq!((told.len(), &kinds[..]), (1, &want[..]));
    let over = |v: &Value| v["event"] == "shell_updated" && v["shell"]["status"] != "running";
    let over = line_where(&mut c, over).await;
    assert_eq!(over["shell"]["status"], "stopped", "it ran on: {over}");
    assert_eq!(over["from_agent"].as_i64(), Some(id), "{over}");
}

#[tokio::test]
async fn a_child_runs_on_the_named_account_and_its_answer_comes_back() {
    let input = count_files(2);
    let env = chat(&[init_line(), spawn_line("t1", input.clone())], HOLD).await;
    let mut c = env.client().await;
    let child = [
        init_line(),
        assistant_text_line("Let me look."),
        bash_line(),
        tool_result_line("b"),
        assistant_text_line("Three files."),
        cost_line("Three files.", 0.25),
    ];
    let second = second_account(&env, &mut c, &child, "").await;
    assert_eq!(second, 2);
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = calls(&mut c, root, "go", 1).await;
    let mut mcp = Mcp::start(&env.argv(0)).await;

    let mut other = input.clone();
    other["account"] = 1.into();
    other["model"] = "fable".into();
    let id = mcp.spawn(&other).await.unwrap();
    let agent = ended(&mut c, id).await;
    let argv = &log_of(&env, "argv ")[0];
    for said in ["--model opus", "--effort low", "--permission-mode auto"] {
        assert!(argv.contains(said), "{said}: {argv}");
    }
    assert!(!argv.contains("--mcp-config"), "an agent starts none");
    assert!(!argv.contains("--name"), "{argv}");
    let told = &log_of(&env, "stdin ")[0];
    let note = "You were started by another chat. Your last message is returned to it.";
    assert!(told.contains(note) && told.contains("How many files are here?"));

    assert_eq!(agent.status, AgentStatus::Done);
    assert_eq!((agent.parent_node_id, agent.chat_id), (reply, root));
    assert_eq!(
        (&agent.tool_call_id[..], &agent.description[..]),
        ("t1", "Count files")
    );
    assert_eq!(
        (agent.account_id, agent.effort.as_deref()),
        (Some(2), Some("low"))
    );
    assert_eq!(agent.model.as_deref(), Some("claude-opus-5-5"));
    assert_eq!(
        (agent.tool_call_count, &agent.recent_tools[..]),
        (1, &["Bash ls".into()][..])
    );
    assert_eq!(agent.answer.as_deref(), Some("Three files."));
    let [task, run] = chat_of(&mut c, id).await;
    assert_eq!(agent.child_node_id, Some(task.id));
    assert_eq!(agent.reply_node_id, Some(run.id));
    assert_eq!(
        task.content.text, "How many files are here?",
        "without our note"
    );
    assert_eq!((task.account_id, run.account_id), (2, 2));
    assert_eq!(task.content.permission_mode, Some(PermissionMode::Auto));
    assert_eq!(
        (run.status, run.content.cost_usd),
        (NodeStatus::Done, Some(0.25))
    );
    all_gone(&env).await;

    assert_eq!(agents(&mut c, root).await, [agent]);
    let nodes = c.nodes(pid).await;
    let row = &nodes.iter().find(|n| n.id == reply).unwrap().content.tools[0];
    assert_eq!(
        (row.kind, &row.name[..]),
        (ToolKind::Agent, "Start an agent")
    );
    assert_eq!(row.input["description"], "Count files");
    assert_eq!(row.input["prompt"], "How many files are here?");

    let said = mcp.call("agent_result", json!({})).await.unwrap();
    let mine = &said["agents"][0];
    assert_eq!(said["agents"].as_array().unwrap().len(), 1);
    assert_eq!(
        (&mine["agent"], &mine["name"]),
        (&json!(id), &json!("Count files"))
    );
    assert_eq!(
        (&mine["status"], &mine["answer"]),
        (&json!("done"), &json!("Three files."))
    );
    assert_eq!(mine["tools"], 1);
    let none = mcp.call("agent_result", json!({})).await.unwrap_err();
    assert!(
        none.contains("no agent whose answer you do not have"),
        "{none}"
    );
    let empty = json!({"agents": [], "wait_secs": 100});
    assert_eq!(mcp.call("agent_result", empty).await.unwrap_err(), none);
    let again = json!({"agents": [id], "wait_secs": 0});
    assert_eq!(
        mcp.call("agent_result", again).await.unwrap()["agents"][0]["answer"],
        "Three files."
    );
    let foreign = mcp.call("agent_result", json!({"agents": [99]})).await;
    assert!(foreign.unwrap_err().contains("started no agent 99"));
}

#[tokio::test]
async fn the_fourth_is_refused_and_turn_slots_are_free() {
    let task = |n: usize| json!({"name": format!("n{n}"), "task": format!("t{n}"), "account": 2});
    let mut lines = vec![init_line()];
    lines.extend((0..5).map(|n| spawn_line(&format!("c{n}"), task(n))));
    let env = chat(&lines, HOLD).await;
    let mut c = env.client().await;
    second_account(&env, &mut c, &[init_line()], HOLD).await;
    let (pid, root) = c.setup(&env.proj()).await;
    calls(&mut c, root, "go", 5).await;
    let mut mcp = Mcp::start(&env.argv(0)).await;
    let mut ids = vec![];
    for n in 0..3 {
        ids.push(mcp.spawn(&task(n)).await.unwrap());
    }
    let full = mcp.spawn(&task(3)).await.unwrap_err();
    assert!(full.contains("3 agents run already in this chat"), "{full}");
    assert_eq!(agents(&mut c, root).await.len(), 3, "nothing was stored");
    let work = c.call("daemon.version", json!({})).await;
    assert_eq!((&work["turns"], &work["agents"]), (&json!(1), &json!(3)));

    let two = json!({"scope": "global", "key": "max_concurrent_turns", "value": 2});
    c.call("settings.set", two).await;
    let other = c.new_chat(pid).await;
    calls(&mut c, other, "hi", 5).await;
    let mut others = Mcp::start(&env.argv(1)).await;
    for n in 0..3 {
        others.spawn(&task(n)).await.unwrap();
    }
    let full = others.spawn(&task(3)).await.unwrap_err();
    assert!(full.contains("3 agents run already in this chat"), "{full}");
    let third = c.new_chat(pid).await;
    let busy = c.start(third, "hi").await.unwrap_err();
    assert_eq!(busy.0, "busy");

    let [first, _] = chat_of(&mut c, ids[0]).await;
    c.call("turn.cancel", json!({"node_id": first.id})).await;
    assert_eq!(ended(&mut c, ids[0]).await.status, AgentStatus::Stopped);
    let said = mcp.call("agent_result", json!({})).await.unwrap();
    let said = said["agents"].as_array().unwrap();
    let status: Vec<_> = said.iter().map(|a| a["status"].as_str().unwrap()).collect();
    assert_eq!(status, ["stopped", "running", "running"]);
    assert_eq!(
        (&said[0]["reason"], &said[1]["doing"]),
        (&json!("cancelled"), &json!("thinking"))
    );
    mcp.spawn(&task(4)).await.unwrap();
}

#[tokio::test]
async fn a_bypass_parent_gets_an_auto_child() {
    let input = json!({"name": "n", "task": "t", "account": 2});
    let env = chat(&[init_line(), spawn_line("t1", input.clone())], HOLD).await;
    let mut c = env.client().await;
    second_account(&env, &mut c, &[init_line(), result_line("ok")], "").await;
    let (_, root) = c.setup(&env.proj()).await;
    let bypass = json!({"node_id": root, "mode": "bypass"});
    c.call("chat.set_mode", bypass).await;
    calls(&mut c, root, "go", 1).await;
    let parent = env.argv(0);
    assert!(parent.contains("--permission-mode bypassPermissions"));
    assert!(!parent.contains("--allowedTools"));
    let id = Mcp::start(&parent).await.spawn(&input).await.unwrap();
    ended(&mut c, id).await;
    let argv = &log_of(&env, "argv ")[0];
    assert!(argv.contains("--permission-mode auto"), "{argv}");
    assert!(!argv.contains("bypass"), "{argv}");
}

fn asks_line(id: &str, input: Value) -> String {
    json!({"type": "control_request", "request_id": id, "request": {
        "subtype": "can_use_tool", "tool_name": "mcp__clerse__spawn_agent",
        "tool_use_id": id, "input": input}})
    .to_string()
}

#[tokio::test]
async fn a_denied_call_starts_nothing_later_either() {
    let on = |account: i64| json!({"name": "n", "task": "t", "account": account});
    let lines = [
        init_line(),
        spawn_line("no", on(1)),
        asks_line("no", on(1)),
        spawn_line("yes", on(2)),
        asks_line("yes", on(2)),
    ];
    let env = chat(&lines, HOLD).await;
    let mut c = env.client().await;
    second_account(&env, &mut c, &[init_line(), result_line("ok")], "").await;
    let (_, root) = c.setup(&env.proj()).await;
    c.start(root, "go").await.unwrap();
    for (decision, account) in [("deny", "Claude"), ("allow", "Second")] {
        let ask = c.control_request().await;
        let says = format!("Auto mode on the account \u{201c}{account}\u{201d}");
        assert!(ask.details[0].contains(&says), "{:?}", ask.details);
        let answer = json!({"request_id": ask.request_id, "decision": decision});
        c.call("permission.respond", answer).await;
    }
    let mut mcp = Mcp::start(&env.argv(0)).await;
    let id = mcp.spawn(&json!({"name": "n", "task": "t"})).await.unwrap();
    let agent = ended(&mut c, id).await;
    assert_eq!(
        (&agent.tool_call_id[..], agent.account_id),
        ("yes", Some(2))
    );
}

#[tokio::test]
async fn a_yes_starts_nothing_once_the_user_has_switched_it_off() {
    let input = json!({"name": "n", "task": "t"});
    let lines = [
        init_line(),
        spawn_line("t1", input.clone()),
        asks_line("t1", input.clone()),
    ];
    let env = chat(&lines, HOLD).await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    c.start(root, "go").await.unwrap();
    let ask = c.control_request().await;
    setting(&mut c, "agents_may_start", json!(false)).await;
    let yes = json!({"request_id": ask.request_id, "decision": "allow"});
    c.call("permission.respond", yes).await;
    let why = Mcp::start(&env.argv(0)).await.spawn(&input).await;
    assert!(why.unwrap_err().contains("switched this off"));
    assert!(agents(&mut c, root).await.is_empty());
}

#[tokio::test]
async fn a_switch_reaches_a_chat_whose_process_waits() {
    let env = Env::new("resume").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let mut last = c.turn(root, "one").await;
    let steps = [(json!(false), 4), (Value::Null, 5)];
    for (turn, (set, tools)) in steps.into_iter().enumerate() {
        setting(&mut c, "agents_may_start", set).await;
        last = c.turn(last, "next").await;
        assert_eq!(spawns(&env), turn + 2, "its list is another one");
        let mut mcp = Mcp::start(&env.argv(turn + 1)).await;
        let list = mcp.ask("tools/list", json!({})).await.unwrap();
        assert_eq!(list["tools"].as_array().unwrap().len(), tools);
    }
    c.turn(last, "and on").await;
    assert_eq!(spawns(&env), 3, "nothing changed");
}

#[tokio::test]
async fn every_start_is_asked_for_and_names_its_account() {
    let input = json!({"name": "n", "task": "t", "account": 2});
    let lines = [
        init_line(),
        spawn_line("t1", input.clone()),
        asks_line("t1", input.clone()),
    ];
    let env = chat(&lines, HOLD).await;
    let mut c = env.client().await;
    second_account(&env, &mut c, &[init_line(), result_line("ok")], "").await;
    let (project, root) = c.setup(&env.proj()).await;
    let tool = "mcp__clerse__spawn_agent";
    env.db().allow_rule(project, "claude", tool, "other");
    setting(&mut c, "model", json!("sonnet")).await;
    c.start(root, "go").await.unwrap();
    let ask = c.control_request().await;
    assert_eq!(ask.allow, Allow::Once);
    let says = ask.details.join("; ");
    for part in [
        "on the account \u{201c}Second\u{201d}",
        "no model is named, so the agent gets the default of that account, sonnet",
    ] {
        assert!(says.contains(part), "{says}");
    }
    assert!(!says.contains("always"), "{says}");
    let yes = json!({"request_id": ask.request_id, "decision": "allow"});
    c.call("permission.respond", yes).await;
    let id = (Mcp::start(&env.argv(0)).await.spawn(&input).await).unwrap();
    ended(&mut c, id).await;
    assert!(log_of(&env, "argv ")[0].contains("--model sonnet"));
}

#[tokio::test]
async fn a_start_that_differs_from_its_card_is_refused() {
    let on = |account: i64| json!({"name": "n", "task": "t", "account": account});
    let lines = [init_line(), spawn_line("t1", on(1)), asks_line("t1", on(2))];
    let env = chat(&lines, HOLD).await;
    let mut c = env.client().await;
    second_account(&env, &mut c, &[init_line(), result_line("ok")], "").await;
    let (_, root) = c.setup(&env.proj()).await;
    c.start(root, "go").await.unwrap();
    let ask = c.control_request().await;
    assert!(ask.details[0].contains("Second"), "{:?}", ask.details);
    let yes = json!({"request_id": ask.request_id, "decision": "allow"});
    c.call("permission.respond", yes).await;
    let mut mcp = Mcp::start(&env.argv(0)).await;
    let why = mcp.spawn(&on(2)).await.unwrap_err();
    assert!(why.contains("something else"), "{why}");
    assert!(agents(&mut c, root).await.is_empty());
}

#[tokio::test]
async fn a_reply_gets_the_answers_of_its_present_chat_only() {
    for then in ["goes on", "clear", "retry"] {
        let input = json!({"name": "n", "task": "t", "account": 2});
        let lines = [
            init_line(),
            spawn_line("t1", input.clone()),
            ask_line("hold on"),
            result_line("ok"),
        ];
        let env = chat(&lines, "").await;
        let mut c = env.client().await;
        let child = [init_line(), assistant_text_line("ok"), result_line("ok")];
        second_account(&env, &mut c, &child, "").await;
        let (_, root) = c.setup(&env.proj()).await;
        let first = calls(&mut c, root, "go", 1).await;
        let ask = c.control_request().await;
        let id = (Mcp::start(&env.argv(0)).await.spawn(&input).await).unwrap();
        ended(&mut c, id).await;
        let yes = json!({"request_id": ask.request_id, "decision": "allow"});
        c.call("permission.respond", yes).await;
        c.finished(first).await;
        match then {
            "retry" => {
                c.call("turn.resend", json!({"node_id": root})).await;
            }
            _ => {
                if then == "clear" {
                    c.call("chat.clear", json!({"node_id": first})).await;
                }
                c.start(first, "more").await.unwrap();
            }
        }
        c.control_request().await;
        let mut mcp = Mcp::start(&env.argv(spawns(&env) - 1)).await;
        let said = mcp.call("agent_result", json!({"agents": [id]})).await;
        match then {
            "goes on" => assert_eq!(said.unwrap()["agents"][0]["answer"], "ok"),
            _ => {
                let why = said.unwrap_err();
                assert!(why.contains("started no agent"), "{then}: {why}");
            }
        }
    }
}

#[tokio::test]
async fn a_call_no_reply_made_is_refused() {
    let input = json!({"name": "n", "task": "asked for", "account": 9});
    let mut pending = input.clone();
    pending["task"] = "asked for too".into();
    let lines = [
        init_line(),
        spawn_line("t1", input.clone()),
        spawn_line("t2", pending),
    ];
    let env = chat(&lines, HOLD).await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let reply = calls(&mut c, root, "go", 2).await;
    let mut mcp = Mcp::start(&env.argv(0)).await;
    let why = mcp.spawn(&input).await.unwrap_err();
    assert!(why.contains("no agent can run on account 9"), "{why}");
    let other = json!({"name": "n", "task": "something else"});
    let mut call = std::pin::pin!(mcp.spawn(&other));
    let early = timeout(Duration::from_secs(1), &mut call).await;
    assert!(early.is_err(), "its line can still come: {early:?}");
    c.call("turn.cancel", json!({"node_id": reply})).await;
    let why = call.await.unwrap_err();
    assert!(why.contains("no running reply"), "{why}");
    assert!(agents(&mut c, root).await.is_empty());
    assert_eq!(spawns(&env), 1);
}

#[tokio::test]
async fn stop_ends_the_children() {
    let task = |n: usize| json!({"name": format!("n{n}"), "task": format!("t{n}"), "account": 2});
    let lines = [
        init_line(),
        spawn_line("c0", task(0)),
        spawn_line("c1", task(1)),
    ];
    let env = chat(&lines, HOLD).await;
    let mut c = env.client().await;
    second_account(&env, &mut c, &[init_line(), bash_line()], HOLD).await;
    let second = env.dir.path().join("second.sh");
    give_command(&second);
    let (_, root) = c.setup(&env.proj()).await;
    let reply = calls(&mut c, root, "go", 2).await;
    let mut mcp = Mcp::start(&env.argv(0)).await;
    let id = mcp.spawn(&task(0)).await.unwrap();
    works(&mut c, id).await;
    c.call("turn.cancel", json!({"node_id": reply})).await;
    let late = mcp.spawn(&task(1)).await.unwrap_err();
    assert!(
        late.contains("over") || late.contains("no running reply"),
        "{late}"
    );
    let agent = ended(&mut c, id).await;
    assert_eq!(agent.status, AgentStatus::Stopped);
    let [_, run] = chat_of(&mut c, id).await;
    assert_eq!(run.content.end, Some(EndReason::Cancelled));
    all_gone(&env).await;
    command_gone(&second, "stopped").await;
    assert_eq!(agents(&mut c, root).await, [agent], "and stays as it is");
}

#[tokio::test]
async fn a_child_that_failed_says_why_in_its_record() {
    let input = count_files(2);
    let env = chat(&[init_line(), spawn_line("t1", input.clone())], HOLD).await;
    let mut c = env.client().await;
    let limit = "You've hit your usage limit.\nTry again at 11:41 PM.";
    let refused = json!({"type": "result", "subtype": "error_during_execution", "is_error": true,
        "result": limit, "session_id": "s"});
    let child = [
        init_line(),
        assistant_text_line("Let me look."),
        refused.to_string(),
    ];
    second_account(&env, &mut c, &child, "").await;
    let (_, root) = c.setup(&env.proj()).await;
    calls(&mut c, root, "go", 1).await;
    let mut mcp = Mcp::start(&env.argv(0)).await;
    let id = mcp.spawn(&input).await.unwrap();
    let agent = ended(&mut c, id).await;
    assert_eq!(agent.status, AgentStatus::Failed);
    let why = agent.answer.as_deref();
    assert_eq!(why, Some("You've hit your usage limit."));
}

#[tokio::test]
async fn a_finished_parent_leaves_none_running() {
    let input = json!({"name": "n", "task": "t", "account": 2});
    let lines = [
        init_line(),
        spawn_line("t1", input.clone()),
        ask_line("hold on"),
        result_line("I did not wait."),
    ];
    let env = chat(&lines, "").await;
    let mut c = env.client().await;
    second_account(&env, &mut c, &[init_line(), bash_line()], HOLD).await;
    let (_, root) = c.setup(&env.proj()).await;
    let reply = calls(&mut c, root, "go", 1).await;
    let mut mcp = Mcp::start(&env.argv(0)).await;
    let ask = c.control_request().await;
    let id = mcp.spawn(&input).await.unwrap();
    works(&mut c, id).await;
    assert_eq!((ask.node_id, ask.agent_id), (reply, None));
    let yes = json!({"request_id": ask.request_id, "decision": "allow"});
    c.call("permission.respond", yes).await;
    let agent = ended(&mut c, id).await;
    assert_eq!(agent.status, AgentStatus::Stopped);
    all_gone(&env).await;

    let why = mcp.call("agent_result", json!({"agents": [id]})).await;
    assert!(why.unwrap_err().contains("no reply of this chat runs"));
    let work = c.call("daemon.version", json!({})).await;
    assert_eq!(
        (&work["turns"], &work["agents"]),
        (&json!(0), &json!(0)),
        "{work}"
    );
}

#[tokio::test]
async fn a_childs_ask_shows_at_its_chats_reply_and_goes_on_with_the_answer() {
    let input = json!({"name": "n", "task": "t", "account": 2});
    let env = chat(&[init_line(), spawn_line("t1", input.clone())], HOLD).await;
    let mut c = env.client().await;
    let asks = json!({"type": "control_request", "request_id": "r", "request": {
        "subtype": "can_use_tool", "tool_name": "Bash", "tool_use_id": "b",
        "input": {"command": "ls"}}});
    let child = [
        init_line(),
        bash_line(),
        asks.to_string(),
        tool_result_line("b"),
        assistant_text_line("Done."),
        result_line("Done."),
    ];
    second_account(&env, &mut c, &child, "").await;
    let (_, root) = c.setup(&env.proj()).await;
    let reply = calls(&mut c, root, "go", 1).await;
    let id = (Mcp::start(&env.argv(0)).await.spawn(&input).await).unwrap();
    let ask = c.control_request().await;
    assert_eq!((ask.node_id, ask.agent_id), (reply, Some(id)));
    assert_eq!((ask.mode, ask.allow), (PermissionMode::Auto, Allow::Always));
    let yes = json!({"request_id": ask.request_id, "decision": "allow"});
    c.call("permission.respond", yes).await;
    assert_eq!(ended(&mut c, id).await.status, AgentStatus::Done);
    let [_, run] = chat_of(&mut c, id).await;
    let call = &run.content.tools[0];
    assert!(call.permission.as_ref().unwrap().resolved_at.is_some());
    assert_eq!(call.result.as_deref(), Some("ok"));
}

#[tokio::test]
async fn a_childs_ask_that_nobody_answers_is_denied_and_stops_nothing() {
    let input = json!({"name": "n", "task": "t", "account": 2});
    let env = chat(&[init_line(), spawn_line("t1", input.clone())], HOLD).await;
    let mut c = env.client().await;
    for (key, value) in [
        ("permission_on_timeout", json!("stop")),
        ("permission_timeout_secs", json!(1)),
    ] {
        let set = json!({"scope": "global", "key": key, "value": value});
        c.call("settings.set", set).await;
    }
    let asks = json!({"type": "control_request", "request_id": "r", "request": {
        "subtype": "can_use_tool", "tool_name": "Bash", "tool_use_id": "b",
        "input": {"command": "ls"}}});
    let child = [
        init_line(),
        bash_line(),
        asks.to_string(),
        assistant_text_line("Then not."),
        result_line("Then not."),
    ];
    second_account(&env, &mut c, &child, "").await;
    let (_, root) = c.setup(&env.proj()).await;
    calls(&mut c, root, "go", 1).await;
    let id = (Mcp::start(&env.argv(0)).await.spawn(&input).await).unwrap();
    c.control_request().await;
    let (allowed, reason) = c.resolved().await;
    assert!(!allowed && reason.contains("timed out"), "{reason}");
    assert_eq!(ended(&mut c, id).await.status, AgentStatus::Done);
    let work = c.call("daemon.version", json!({})).await;
    assert_eq!(work["turns"], json!(1), "its chat's reply goes on");
}

#[tokio::test]
async fn a_childs_question_is_handed_back_when_its_time_is_over() {
    let input = json!({"name": "n", "task": "t", "account": 2});
    let env = chat(&[init_line(), spawn_line("t1", input.clone())], HOLD).await;
    let mut c = env.client().await;
    let set = json!({"scope": "global", "key": "permission_timeout_secs", "value": 1});
    c.call("settings.set", set).await;
    let asks = json!({"type": "control_request", "request_id": "r", "request": {
        "subtype": "can_use_tool", "tool_name": "AskUserQuestion", "tool_use_id": "q",
        "input": {"questions": [{"question": "Which?", "options": [{"label": "A"}]}]}}});
    let child = [
        init_line(),
        asks.to_string(),
        assistant_text_line("I took A."),
        result_line("I took A."),
    ];
    second_account(&env, &mut c, &child, "").await;
    let (_, root) = c.setup(&env.proj()).await;
    let reply = calls(&mut c, root, "go", 1).await;
    let id = (Mcp::start(&env.argv(0)).await.spawn(&input).await).unwrap();
    let ask = c.control_request().await;
    assert_eq!((ask.node_id, ask.agent_id), (reply, Some(id)));
    assert!(ask.deadline_ms.is_some());
    assert!(c.resolved().await.1.contains("timed out"));
    assert_eq!(ended(&mut c, id).await.status, AgentStatus::Done);
}

#[tokio::test]
async fn children_are_no_chats_and_their_cost_is_their_chats() {
    let input = json!({"name": "n", "task": "t", "account": 2});
    let lines = [
        init_line(),
        spawn_line("t1", input.clone()),
        ask_line("hold on"),
        cost_line("ok", 1.0),
    ];
    let env = chat(&lines, "").await;
    let mut c = env.client().await;
    second_account(&env, &mut c, &[init_line(), cost_line("ok", 0.5)], "").await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = calls(&mut c, root, "go", 1).await;
    let ask = c.control_request().await;
    let id = (Mcp::start(&env.argv(0)).await.spawn(&input).await).unwrap();
    ended(&mut c, id).await;
    let yes = json!({"request_id": ask.request_id, "decision": "allow"});
    c.call("permission.respond", yes).await;
    c.finished(reply).await;
    let listed: Vec<_> = c.nodes(pid).await.iter().map(|n| n.id).collect();
    assert_eq!(listed, [root, reply]);
    let report = json!({"days": 1, "tz_offset_min": 0});
    let report = c.call("usage.cost", report).await;
    let by_chat = report["by_chat"].as_array().unwrap();
    assert_eq!(by_chat.len(), 1, "{report}");
    assert_eq!(
        (&by_chat[0]["root_node"], &by_chat[0]["usd"]),
        (&json!(root), &json!(1.5))
    );
    let [task, _] = chat_of(&mut c, id).await;
    assert_eq!(task.content.title, None);
}

#[tokio::test]
async fn a_btws_key_starts_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, lines: &[String]| {
        let path = dir.path().join(name);
        std::fs::write(&path, lines.join("\n")).unwrap();
        path.to_str().unwrap().to_owned()
    };
    let turn = write("turn.ndjson", &[init_line(), result_line("ok")]);
    let input = json!({"name": "n", "task": "t"});
    let btw = write(
        "btw.ndjson",
        &[init_line(), spawn_line("t1", input.clone())],
    );
    let extra = format!("FAKE_CLAUDE_ASIDE_FIXTURE='{btw}' {HOLD}");
    let env = Env::build(dir, &turn, &extra).await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "one").await;
    let ask = json!({"node_id": reply, "prompt": "quick"});
    c.call("aside.ask", ask).await;
    until("the btw starts", || spawns(&env) == 2).await;
    let mut mcp = Mcp::start(&env.argv(1)).await;
    let tools = mcp.ask("tools/list", json!({})).await.unwrap();
    assert_eq!(tools["tools"].as_array().unwrap().len(), 5);
    let why = mcp.spawn(&input).await.unwrap_err();
    assert_eq!(why, "a side question cannot start agents");
    let send = mcp
        .call("send_message", json!({"to": root, "text": "t"}))
        .await;
    assert_eq!(
        send.unwrap_err(),
        "a side question cannot write to other chats"
    );
    assert!(agents(&mut c, root).await.is_empty());
}

#[tokio::test]
async fn with_no_agents_allowed_no_chat_has_the_tools() {
    for limit in ["max_agents", "max_agents_per_chat"] {
        let env = Env::synthetic(&[init_line(), result_line("ok")]).await;
        let mut c = env.client().await;
        let (_, root) = c.setup(&env.proj()).await;
        for action in ["write", "open", "branch"] {
            setting(&mut c, &format!("agents_may_{action}"), json!(false)).await;
        }
        let first = c.turn(root, "one").await;
        assert!(env.argv(0).contains("--mcp-config"));
        setting(&mut c, limit, json!(0)).await;
        let second = c.turn(first, "two").await;
        assert_eq!(spawns(&env), 2, "{limit}: the process that has them stays");
        assert!(!env.argv(1).contains("--mcp-config"), "{limit}");
        setting(&mut c, limit, Value::Null).await;
        setting(&mut c, "agents_may_start", json!(false)).await;
        c.turn(second, "three").await;
        let mut mcp = Mcp::start(&env.argv(2)).await;
        let tools = mcp.ask("tools/list", json!({})).await.unwrap();
        let tools = tools["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 1, "what was started before can be collected");
        assert_eq!(tools[0]["name"], "agent_result");
    }
}

#[tokio::test]
async fn where_no_agent_may_run_a_chat_can_still_write() {
    for limit in ["max_agents", "max_agents_per_chat"] {
        let env = Env::synthetic(&[init_line(), result_line("ok")]).await;
        let mut c = env.client().await;
        let (_, root) = c.setup(&env.proj()).await;
        setting(&mut c, limit, json!(0)).await;
        c.turn(root, "one").await;
        let mut mcp = Mcp::start(&env.argv(0)).await;
        let tools = mcp.ask("tools/list", json!({})).await.unwrap();
        let names = tools["tools"].as_array().unwrap().iter();
        let names: Vec<_> = names.map(|tool| tool["name"].as_str().unwrap()).collect();
        assert_eq!(
            names,
            ["send_message", "open_chat", "branch_chat", "agent_result"],
            "{limit}"
        );
    }
}

const LATER: &str = "I've started a subagent and report when it is done.";

async fn left_to(jobs: &[&str], extra: &str) -> (Env, Client, Mcp, i64, i64) {
    let input = count_files(2);
    let held = [init_line(), spawn_line("t1", input.clone())];
    let env = chat(&held, HOLD).await;
    let mut c = env.client().await;
    let mut child = vec![init_line()];
    for job in jobs {
        let id = format!("toolu_{job}");
        let task = json!({"description": format!("Job {job}"), "prompt": "work"});
        child.push(call(&id, "Agent", task));
        child.push(started(job, &id, "local_agent"));
        child.push(agent_says(&id, "Let me count."));
        child.push(tool_result_line(&id));
    }
    child.push(assistant_text_line(LATER));
    child.push(cost_line(LATER, 0.25));
    let dir = env.dir.path().to_owned();
    let own = [
        init_line(),
        assistant_text_line("Three files."),
        cost_line("Three files.", 0.125),
    ];
    std::fs::write(dir.join("own.ndjson"), own.join("\n")).unwrap();
    let extra = format!(
        "FAKE_CLAUDE_SHELLS='{0}' FAKE_CLAUDE_OWN_FIXTURE='{0}/own.ndjson' {extra}",
        dir.display()
    );
    second_account(&env, &mut c, &child, &extra).await;
    let (_, root) = c.setup(&env.proj()).await;
    let reply = calls(&mut c, root, "go", 1).await;
    let mut mcp = Mcp::start(&env.argv(0)).await;
    let id = mcp.spawn(&input).await.unwrap();
    let read = || !(log_of(&env, "stdin ").iter()).any(|l| l.contains("get_context_usage"));
    until("its first turn is over", || !read()).await;
    let now = mcp.call("agent_result", json!({"wait_secs": 0})).await;
    assert_eq!(now.unwrap()["agents"][0]["status"], "running");
    (env, c, mcp, reply, id)
}

async fn over_for_good(env: &Env, c: &mut Client, agent: &Agent) {
    all_gone(env).await;
    let work = c.call("daemon.version", json!({})).await;
    assert_eq!(work["agents"], json!(0), "{work}");
    let now = agents(c, agent.chat_id).await;
    assert!(now.contains(agent), "{now:?}");
    let runs = now.iter().any(|a| a.status == AgentStatus::Running);
    assert!(!runs, "{now:?}");
}

#[tokio::test]
async fn an_agent_that_leaves_work_to_its_own_answers_with_the_last_report() {
    for (extra, how) in [("", "0"), ("FAKE_CLAUDE_HANDBACK=1", "0"), ("", "1")] {
        let (env, mut c, mut mcp, _, id) = left_to(&["a1", "a2"], extra).await;
        end(&env, "a1");
        let three =
            |e: &Event| matches!(e, Event::AssistantDelta { text, .. } if text == "Three files.");
        c.wait_event(three).await;
        let now = mcp.call("agent_result", json!({"wait_secs": 0})).await;
        assert_eq!(now.unwrap()["agents"][0]["status"], "running", "a2 works");
        end_as(&env, "a2", how);
        let agent = ended(&mut c, id).await;
        assert_eq!(agent.status, AgentStatus::Done);
        assert_eq!(agent.answer.as_deref(), Some("Three files."));
        let said = mcp.call("agent_result", json!({})).await.unwrap();
        assert_eq!(said["agents"][0]["answer"], "Three files.", "that alone");
        let again = mcp.call("agent_result", json!({})).await;
        assert!(again.is_err(), "one answer");
        let [_, run] = chat_of(&mut c, id).await;
        let whole = format!("{LATER}\n\nThree files.\n\nThree files.");
        assert_eq!(run.content.text, whole);
        assert_eq!(run.content.cost_usd, Some(0.5));
        over_for_good(&env, &mut c, &agent).await;
    }
}

#[tokio::test]
async fn an_agent_whose_own_agent_does_not_report_fails_and_says_so() {
    for (how, why) in [
        ("stopped", "without a report"),
        ("no report", "without a report"),
        ("dies", "exited without a result"),
    ] {
        let (env, mut c, mut mcp, _, id) = left_to(&["a1"], "").await;
        match how {
            "dies" => kill(&log_of(&env, "pid ")[0]),
            how => end_as(&env, "a1", how),
        }
        let agent = ended(&mut c, id).await;
        assert_eq!(agent.status, AgentStatus::Failed, "{how}");
        let said = mcp.call("agent_result", json!({})).await.unwrap();
        let said = &said["agents"][0];
        assert_eq!(
            (&said["status"], &said["answer"]),
            (&json!("failed"), &json!(LATER))
        );
        assert!(said["reason"].as_str().unwrap().contains(why), "{said}");
        let [_, run] = chat_of(&mut c, id).await;
        assert_eq!(run.content.cost_usd, Some(0.25), "{how}");
        over_for_good(&env, &mut c, &agent).await;
    }
}

pub(crate) fn kill(pid: &str) {
    let killed = std::process::Command::new("kill")
        .args(["-9", pid])
        .status();
    assert!(killed.unwrap().success());
}

#[tokio::test]
async fn a_stop_ends_an_agent_that_waits_for_its_own() {
    for whose in ["the agent's", "the chat's", "the chat's, deaf"] {
        let extra = match whose {
            "the chat's, deaf" => "FAKE_CLAUDE_DEAF=1",
            _ => "",
        };
        let (env, mut c, _mcp, reply, id) = left_to(&["a1", "a2"], extra).await;
        let [task, _] = chat_of(&mut c, id).await;
        let node = match whose {
            "the agent's" => task.id,
            _ => reply,
        };
        c.call("turn.cancel", json!({"node_id": node})).await;
        let agent = ended(&mut c, id).await;
        assert_eq!(agent.status, AgentStatus::Stopped, "{whose}");
        let [_, run] = chat_of(&mut c, id).await;
        assert_eq!(run.content.end, Some(EndReason::Cancelled));
        assert_eq!(run.content.cost_usd, Some(0.25), "{whose}");
        let asked = log_of(&env, "stdin ");
        assert!(
            asked.iter().any(|l| l.contains(r#""interrupt""#)),
            "{whose}"
        );
        over_for_good(&env, &mut c, &agent).await;
    }
}

#[tokio::test]
async fn a_daemon_that_ends_takes_an_agent_that_waits_along() {
    let (mut env, c, mcp, _, id) = left_to(&["a1"], "").await;
    drop((c, mcp));
    env.restart().await;
    all_gone(&env).await;
    let mut c = env.client().await;
    let [task, run] = chat_of(&mut c, id).await;
    assert_eq!(run.content.end, Some(EndReason::DaemonRestarted));
    assert_eq!(run.content.text, LATER);
    let all = agents(&mut c, task.id).await;
    assert!(
        all.iter().all(|a| a.status != AgentStatus::Running),
        "{all:?}"
    );
}
