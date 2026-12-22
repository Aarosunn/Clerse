//! Turns the CLI starts by itself while an agent works in the background (ADR 0009): each is a reply
//! of its own, since an interrupt would end the agents.

use crate::harness::{
    Client, Env, ask_line, init_line, perm_of, result_line, spawns, tool_result_line, tool_use_line,
};
use clerse_protocol::{
    AgentStatus, EndReason, Event, Node, NodeStatus, PermissionOutcome, Role, ShellStatus,
};
use serde_json::{Value, json};

fn call(id: &str, name: &str, input: Value) -> String {
    json!({"type": "assistant", "parent_tool_use_id": null, "session_id": "s", "message": {
        "content": [{"type": "tool_use", "id": id, "name": name, "input": input}]}})
    .to_string()
}

fn started(task: &str, call: &str, kind: &str) -> String {
    json!({"type": "system", "subtype": "task_started", "task_id": task, "tool_use_id": call,
        "description": format!("Job {task}"), "is_backgrounded": true, "task_type": kind})
    .to_string()
}

/// `total`: what the session has cost.
fn over(text: &str, total: f64) -> String {
    let mut line: Value = serde_json::from_str(&result_line(text)).unwrap();
    line["total_cost_usd"] = total.into();
    line.to_string()
}

fn says(text: &str) -> String {
    json!({"type": "assistant", "parent_tool_use_id": null, "session_id": "s", "message": {
        "content": [{"type": "text", "text": text}]}})
    .to_string()
}

/// A first turn that leaves the agents `a1`, `a2` and the shell `b1` running. The CLI's own turns are
/// `own`, later ones of ours `later`.
async fn env(own: &[String], later: &[String]) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let mut lines = vec![init_line()];
    for (task, kind) in [
        ("a1", "local_agent"),
        ("a2", "local_agent"),
        ("b1", "local_bash"),
    ] {
        let id = format!("toolu_{task}");
        lines.push(match kind {
            "local_bash" => call(&id, "Bash", json!({"command": "serve"})),
            _ => call(
                &id,
                "Agent",
                json!({"description": format!("Job {task}"), "prompt": "work"}),
            ),
        });
        lines.push(started(task, &id, kind));
        lines.push(tool_result_line(&id));
    }
    lines.push(over("started", 0.01));
    let write = |name: &str, lines: &[String]| {
        let path = dir.path().join(name);
        std::fs::write(&path, lines.join("\n")).unwrap();
        path.to_str().unwrap().to_owned()
    };
    let (first, own) = (write("first.ndjson", &lines), write("own.ndjson", own));
    let later = write("later.ndjson", later);
    let extra = format!(
        "FAKE_CLAUDE_SHELLS='{}' FAKE_CLAUDE_OWN_FIXTURE='{own}' FAKE_CLAUDE_LATER_FIXTURE='{later}' \
         FAKE_CLAUDE_RESUMED_FIXTURE='{later}'",
        dir.path().display(),
    );
    Env::build(dir, &first, &extra).await
}

fn short(text: &str) -> Vec<String> {
    vec![init_line(), says(text), over(text, 0.05)]
}

/// It calls a tool, and waits for the user's answer.
fn asking() -> Vec<String> {
    let mut ask: Value = serde_json::from_str(&ask_line("t1")).unwrap();
    ask["request"]["tool_use_id"] = "t1".into();
    vec![
        init_line(),
        tool_use_line("t1"),
        ask.to_string(),
        tool_result_line("t1"),
        says("Mine."),
        over("Mine.", 0.05),
    ]
}

fn end(env: &Env, task: &str) {
    let dir = env.dir.path();
    std::fs::write(dir.join("tmp"), "0").unwrap();
    std::fs::rename(dir.join("tmp"), dir.join(format!("{task}.end"))).unwrap();
}

/// The next message nobody wrote.
async fn woken(c: &mut Client) -> Node {
    let ev = c
        .wait_event(|e| matches!(e, Event::NodeCreated { node } if node.content.woken))
        .await;
    let Event::NodeCreated { node } = ev else {
        unreachable!()
    };
    node
}

async fn reply_to(c: &mut Client, message: &Node) -> Node {
    (c.nodes(message.project_id).await.into_iter())
        .find(|n| n.parent_id == Some(message.id))
        .unwrap()
}

async fn statuses(c: &mut Client, reply: i64) -> Vec<AgentStatus> {
    let agents = c.call("agent.list", json!({"node_id": reply})).await;
    let agents: Vec<clerse_protocol::Agent> = serde_json::from_value(agents).unwrap();
    agents.iter().map(|a| a.status).collect()
}

async fn begin(env: &Env) -> (Client, i64, i64) {
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "start").await;
    (c, pid, a1)
}

async fn allow(c: &mut Client, request: String) {
    let yes = json!({"request_id": request, "decision": "allow"});
    c.call("permission.respond", yes).await;
}

fn interrupts(env: &Env) -> usize {
    env.log().matches(r#""subtype":"interrupt""#).count()
}

const RUNS: AgentStatus = AgentStatus::Running;

#[tokio::test]
async fn an_agents_end_becomes_a_reply_and_the_other_agent_goes_on() {
    let mut env = env(&asking(), &short("Yours.")).await;
    let (mut c, pid, first) = begin(&env).await;
    assert_eq!(statuses(&mut c, first).await, [RUNS, RUNS]);
    end(&env, "a1");
    let message = woken(&mut c).await;
    assert_eq!(
        message.content.text,
        "Agent \u{201c}Job a1\u{201d} finished"
    );
    assert_eq!((message.parent_id, message.role), (Some(first), Role::User));
    let card = c.control_request().await;
    let reply = reply_to(&mut c, &message).await;
    assert_eq!((card.node_id, card.agent_id), (reply.id, None));
    assert_eq!(reply.status, NodeStatus::Streaming);
    let version = c.call("daemon.version", json!({})).await;
    assert_eq!(
        (&version["turns"], &version["agents"]),
        (&json!(1), &json!(1))
    );
    // As for any reply that runs.
    let busy = c.start(reply.id, "meanwhile").await.unwrap_err();
    assert_eq!(busy.0, "busy");
    allow(&mut c, card.request_id).await;
    c.finished(reply.id).await;

    let nodes = c.nodes(pid).await;
    let done = nodes.iter().find(|n| n.id == reply.id).unwrap();
    assert_eq!(done.content.text, "Mine.");
    assert_eq!(done.status, NodeStatus::Done);
    assert!((done.content.cost_usd.unwrap() - 0.04).abs() < 1e-9);
    assert_eq!(perm_of(&nodes).outcome, PermissionOutcome::Allowed);
    assert_eq!(statuses(&mut c, first).await, [AgentStatus::Done, RUNS]);
    assert_eq!(interrupts(&env), 0);

    let again = c.try_call("turn.resend", json!({"node_id": message.id}));
    assert_eq!(again.await.unwrap_err().0, "bad_request");
    c.turn(reply.id, "go on").await;
    assert_eq!(spawns(&env), 1, "in the same process: {}", env.log());
    assert_eq!(statuses(&mut c, first).await, [AgentStatus::Done, RUNS]);

    drop(c);
    env.restart().await;
    let mut c = env.client().await;
    let after = c.nodes(pid).await;
    let kept = after.iter().find(|n| n.id == message.id).unwrap();
    assert_eq!(kept.content.text, message.content.text);
    assert!(kept.content.woken && after.iter().any(|n| n.id == reply.id));
}

#[tokio::test]
async fn a_shells_end_is_told_that_way_too_and_no_reply_comes_after_the_last_agent() {
    let env = env(&asking(), &short("Yours.")).await;
    let (mut c, pid, first) = begin(&env).await;
    end(&env, "b1");
    let message = woken(&mut c).await;
    assert_eq!(
        message.content.text,
        "Command \u{201c}Job b1\u{201d} finished"
    );
    let reply = reply_to(&mut c, &message).await;
    let card = c.control_request().await;
    allow(&mut c, card.request_id).await;
    c.finished(reply.id).await;
    let shells = c.call("shell.list", json!({"node_id": first})).await;
    assert_eq!(
        shells[0]["told"], true,
        "Claude knows, nobody has to tell it"
    );

    end(&env, "a1");
    let message = woken(&mut c).await;
    assert_eq!(message.parent_id, Some(reply.id));
    let reply = reply_to(&mut c, &message).await;
    let card = c.control_request().await;
    allow(&mut c, card.request_id).await;
    c.finished(reply.id).await;
    let nodes = c.nodes(pid).await;
    let (before, cost) = (nodes.len(), nodes.last().unwrap().content.cost_usd);
    end(&env, "a2");
    c.wait_event(|e| matches!(e, Event::NodeUpdated { node } if node.id == reply.id && node.content.cost_usd > cost))
        .await;
    c.turn(reply.id, "go on").await;
    assert_eq!(interrupts(&env), 1, "nothing is left that it could end");
    assert_eq!(c.nodes(pid).await.len(), before + 2);
}

#[tokio::test]
async fn a_stop_ends_the_clis_own_turn_and_the_agents_but_no_shell() {
    let env = env(&asking(), &short("Yours.")).await;
    let (mut c, _, first) = begin(&env).await;
    end(&env, "a1");
    let message = woken(&mut c).await;
    c.control_request().await;
    let reply = reply_to(&mut c, &message).await;
    c.call("turn.cancel", json!({"node_id": reply.id})).await;
    c.finished(reply.id).await;
    let reply = reply_to(&mut c, &message).await;
    assert_eq!(reply.content.end, Some(EndReason::Cancelled));
    let now = statuses(&mut c, first).await;
    assert_eq!(now, [AgentStatus::Done, AgentStatus::Stopped]);
    let shells = c.call("shell.list", json!({"node_id": first})).await;
    assert_eq!(shells[0]["status"], json!(ShellStatus::Running));
    c.turn(reply.id, "go on").await;
    assert_eq!(spawns(&env), 1, "{}", env.log());
}

/// The chat went on in another process: the old one's own reply has a window of its own.
#[tokio::test]
async fn the_reply_is_a_branch_when_its_chat_went_on_without_that_process() {
    let env = env(&short("Mine."), &short("Yours.")).await;
    let (mut c, _, first) = begin(&env).await;
    let (next, _) = c.turn_with(first, "other", json!({"model": "opus"})).await;
    assert_eq!(spawns(&env), 2);
    end(&env, "a1");
    let message = woken(&mut c).await;
    assert_eq!(message.parent_id, Some(first));
    assert!(message.content.branch_head && message.content.branch_of == Some(next));
    assert!(message.content.title.is_some());
    let reply = reply_to(&mut c, &message).await;
    c.finished(reply.id).await;
    assert_eq!(interrupts(&env), 0);
}

/// Nothing goes on with rights the chat gave up, nor in a chat that was deleted.
#[tokio::test]
async fn a_turn_that_may_not_go_on_is_interrupted() {
    for deleted in [false, true] {
        let env = env(&asking(), &short("Yours.")).await;
        let mut c = env.client().await;
        let (pid, root) = c.setup(&env.proj()).await;
        let mode = |m: &str| json!({"node_id": root, "mode": m});
        c.call("chat.set_mode", mode("bypass")).await;
        let first = c.turn(root, "start").await;
        if deleted {
            c.call("node.delete", json!({"node_id": first})).await;
        } else {
            c.call("chat.set_mode", mode("auto")).await;
        }
        let before = c.nodes(pid).await.len();
        end(&env, "a1");
        c.wait_event(
            |e| matches!(e, Event::AgentUpdated { agent } if agent.status == AgentStatus::Stopped),
        )
        .await;
        assert_eq!(interrupts(&env), 1);
        assert_eq!(c.nodes(pid).await.len(), before);
        let shells = c.call("shell.running", json!({})).await;
        assert_eq!(shells.as_array().unwrap().len(), 1, "that one goes on");
    }
}

/// A turn that fails is no click on Stop.
#[tokio::test]
async fn an_error_leaves_the_agents_in_the_background() {
    let mut failed: Value = serde_json::from_str(&result_line("API Error: 529")).unwrap();
    failed["is_error"] = true.into();
    failed["api_error_status"] = 529.into();
    let later = [init_line(), failed.to_string()];
    let env = env(&short("Mine."), &later).await;
    let (mut c, _, first) = begin(&env).await;
    let next = c.start(first, "fail").await.unwrap()["assistant_node"]["id"]
        .as_i64()
        .unwrap();
    c.finished(next).await;
    end(&env, "a1");
    let message = woken(&mut c).await;
    assert_eq!(message.parent_id, Some(next));
    assert_eq!(statuses(&mut c, first).await, [AgentStatus::Done, RUNS]);
    assert_eq!(spawns(&env), 1);
}
