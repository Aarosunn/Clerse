//! Turns the CLI starts by itself when an agent has ended, or while one works in the background (ADR
//! 0009): each is a reply of its own. It has the agent's answer, or an interrupt would end the agents.

use crate::harness::{
    Client, Env, ask_line, init_line, last_stdin, perm_of, result_line, send_signal, spawns,
    tool_result_line, tool_use_line,
};
use crate::sessions::fake_pids;
use crate::shells::{shells, told_of};
use clerse_protocol::{
    AgentStatus, EndReason, Event, Node, NodeStatus, PermissionOutcome, Role, ShellStatus,
};
use serde_json::{Value, json};

pub(crate) fn call(id: &str, name: &str, input: Value) -> String {
    json!({"type": "assistant", "parent_tool_use_id": null, "session_id": "s", "message": {
        "content": [{"type": "tool_use", "id": id, "name": name, "input": input}]}})
    .to_string()
}

pub(crate) fn started(task: &str, call: &str, kind: &str) -> String {
    json!({"type": "system", "subtype": "task_started", "task_id": task, "tool_use_id": call,
        "description": format!("Job {task}"), "is_backgrounded": true, "task_type": kind})
    .to_string()
}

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

pub(crate) fn agent_says(call: &str, text: &str) -> String {
    let mut line: Value = serde_json::from_str(&says(text)).unwrap();
    line["parent_tool_use_id"] = call.into();
    line.to_string()
}

async fn env(own: &[String], later: &[String]) -> Env {
    env_with(own, later, "").await
}

async fn env_with(own: &[String], later: &[String], extra: &str) -> Env {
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
        if kind == "local_agent" {
            lines.push(agent_says(&id, &format!("Found by {task}.")));
        }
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
         FAKE_CLAUDE_RESUMED_FIXTURE='{later}' {extra}",
        dir.path().display(),
    );
    Env::build(dir, &first, &extra).await
}

fn short(text: &str) -> Vec<String> {
    vec![init_line(), says(text), over(text, 0.05)]
}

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

pub(crate) fn end(env: &Env, task: &str) {
    end_as(env, task, "0");
}

pub(crate) fn end_as(env: &Env, task: &str, how: &str) {
    let dir = env.dir.path();
    std::fs::write(dir.join("tmp"), how).unwrap();
    std::fs::rename(dir.join("tmp"), dir.join(format!("{task}.end"))).unwrap();
}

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

async fn allowed(c: &mut Client) -> Node {
    let message = woken(c).await;
    let reply = reply_to(c, &message).await;
    let card = c.control_request().await;
    allow(c, card.request_id).await;
    c.finished(reply.id).await;
    reply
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
    let busy = c.start(reply.id, "meanwhile").await.unwrap_err();
    assert_eq!(busy.0, "busy");
    let late = json!({"node_id": first, "prompt": "meanwhile", "goes_on": true});
    let late = c.try_call("turn.send", late).await.unwrap_err();
    assert_eq!(late.0, "went_on");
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
async fn a_shells_end_is_told_that_way_too_and_the_last_agents_end_as_well() {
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
    let before = c.nodes(pid).await.len();
    end(&env, "a2");
    let message = woken(&mut c).await;
    assert_eq!(message.parent_id, Some(reply.id));
    let reply = reply_to(&mut c, &message).await;
    let card = c.control_request().await;
    assert_eq!(card.node_id, reply.id, "it asks as any reply does");
    allow(&mut c, card.request_id).await;
    c.finished(reply.id).await;
    c.turn(reply.id, "go on").await;
    assert_eq!((interrupts(&env), spawns(&env)), (0, 1));
    assert_eq!(c.nodes(pid).await.len(), before + 4);
}

#[tokio::test]
async fn each_agents_report_is_a_reply_and_the_empty_turns_leave_nothing() {
    let env = env_with(&short("Mine."), &short("Yours."), "FAKE_CLAUDE_HANDBACK=1").await;
    let (mut c, pid, mut tip) = begin(&env).await;
    let before = c.nodes(pid).await.len();
    end(&env, "b1");
    let message = woken(&mut c).await;
    tip = {
        assert_eq!(message.parent_id, Some(tip));
        let reply = reply_to(&mut c, &message).await;
        c.finished(reply.id).await;
        reply.id
    };
    end(&env, "a1");
    let message = woken(&mut c).await;
    assert_eq!(message.parent_id, Some(tip));
    tip = reply_to(&mut c, &message).await.id;
    c.finished(tip).await;

    let none = json!({"scope": "global", "key": "live_memory_mb", "value": 0});
    c.call("settings.set", none).await;
    let mode = json!({"node_id": message.id, "mode": "bypass"});
    c.call("chat.set_mode", mode).await;
    end(&env, "a2");
    let message = woken(&mut c).await;
    assert_eq!(
        message.content.text,
        "Agent \u{201c}Job a2\u{201d} finished"
    );
    assert_eq!(message.parent_id, Some(tip));
    let reply = reply_to(&mut c, &message).await;
    c.finished(reply.id).await;
    let nodes = c.nodes(pid).await;
    assert_eq!(nodes.len(), before + 6, "nothing of the empty turns");
    let last = nodes.iter().find(|n| n.id == reply.id).unwrap();
    assert_eq!(last.content.text, "Mine.");
    assert_eq!((interrupts(&env), spawns(&env)), (0, 1));
}

#[tokio::test]
async fn a_shell_that_ends_after_the_last_agent_is_not_told() {
    let env = env_with(&asking(), &short("Yours."), "FAKE_CLAUDE_HANDBACK=1").await;
    let (mut c, pid, first) = begin(&env).await;
    for task in ["a1", "a2"] {
        end(&env, task);
        allowed(&mut c).await;
    }
    let shell = shells(&mut c, first).await[0].id;
    let nodes = c.nodes(pid).await;
    let (before, last) = (nodes.len(), nodes.last().unwrap());
    let (last, cost) = (last.id, last.content.cost_usd);
    end(&env, "b1");
    c.wait_event(|e| matches!(e, Event::NodeUpdated { node } if node.id == last && node.content.cost_usd > cost))
        .await;
    let note = told_of(&mut c, shell).await;
    assert!(
        !note.content.woken,
        "Clerse tells it, not a turn of the CLI"
    );
    assert_eq!(note.parent_id, Some(last));
    let reply = reply_to(&mut c, &note).await.id;
    c.finished(reply).await;
    c.turn(reply, "go on").await;
    assert_eq!(c.nodes(pid).await.len(), before + 4);
    assert_eq!((interrupts(&env), spawns(&env)), (1, 1));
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

#[tokio::test]
async fn a_stop_where_only_agents_work_ends_them() {
    for extra in ["", "FAKE_CLAUDE_CONTEXT=silent"] {
        let env = env_with(&short("Mine."), &short("Yours."), extra).await;
        let (mut c, pid, first) = begin(&env).await;
        let before = c.nodes(pid).await.len();
        c.call("turn.cancel", json!({"node_id": first})).await;
        for _ in 0..2 {
            c.wait_event(|e| matches!(e, Event::AgentUpdated { agent } if agent.status == AgentStatus::Stopped))
                .await;
        }
        let shells = c.call("shell.list", json!({"node_id": first})).await;
        assert_eq!(shells[0]["status"], json!(ShellStatus::Running));
        end(&env, "b1");
        let note = told_of(&mut c, shells[0]["id"].as_i64().unwrap()).await;
        let told = reply_to(&mut c, &note).await.id;
        c.finished(told).await;
        c.turn(told, "go on").await;
        assert_eq!((interrupts(&env), spawns(&env)), (2, 1), "{}", env.log());
        assert_eq!(c.nodes(pid).await.len(), before + 4);
    }
}

#[tokio::test]
async fn a_stop_of_a_message_that_waits_for_a_reply_to_settle_ends_the_agents_of_that() {
    let silent = "FAKE_CLAUDE_CONTEXT=silent";
    let env = env_with(&short("Mine."), &short("Yours."), silent).await;
    let (mut c, _, first) = begin(&env).await;
    let sent = c.start(first, "wait").await.unwrap();
    let next = sent["assistant_node"]["id"].as_i64().unwrap();
    assert_eq!(statuses(&mut c, first).await, [RUNS, RUNS]);
    c.call("turn.cancel", json!({"node_id": next})).await;
    for _ in 0..2 {
        c.wait_event(
            |e| matches!(e, Event::AgentUpdated { agent } if agent.status == AgentStatus::Stopped),
        )
        .await;
    }
    let shells = c.call("shell.list", json!({"node_id": first})).await;
    assert_eq!(shells[0]["status"], json!(ShellStatus::Running));
    assert!(!env.log().contains(r#""text":"wait""#), "{}", env.log());
}

#[tokio::test]
async fn a_message_that_was_stopped_behind_a_report_goes_along_with_the_next() {
    let mut report = asking();
    report.insert(1, says("The report."));
    let signs = tempfile::tempdir().unwrap();
    let begins = signs.path().join("begins");
    let sign = format!("FAKE_CLAUDE_OWN_SIGN='{}'", begins.display());
    let env = env_with(&report, &short("Yours."), &sign).await;
    let (mut c, pid, first) = begin(&env).await;
    end(&env, "a1");
    c.wait_event(
        |e| matches!(e, Event::AgentUpdated { agent } if agent.status == AgentStatus::Done),
    )
    .await;
    let two = c.start(first, "the second one").await.unwrap();
    std::fs::write(&begins, "").unwrap();
    let two = two["assistant_node"]["id"].as_i64().unwrap();
    let card = c.control_request().await;
    assert_eq!(card.node_id, two);
    c.call("turn.cancel", json!({"node_id": two})).await;
    c.finished(two).await;
    let nodes = c.nodes(pid).await;
    let reply = nodes.iter().find(|n| n.id == two).unwrap();
    assert_eq!(reply.content.end, Some(EndReason::Cancelled));
    assert_eq!(reply.content.text, "The report.");
    let heard = |text: &str| {
        let log = env.log();
        let lines = log.lines().filter(|l| l.contains(r#""type":"user""#));
        lines.filter(|l| l.contains(text)).count()
    };
    assert_eq!(heard("the second one"), 0);
    c.turn(two, "the third one").await;
    assert_eq!((heard("the second one"), heard("the third one")), (1, 1));
}

#[tokio::test]
async fn a_message_that_was_cut_off_behind_a_report_goes_along_with_the_next() {
    for restart in [true, false] {
        let mut report = asking();
        report.insert(1, says("The report."));
        let signs = tempfile::tempdir().unwrap();
        let begins = signs.path().join("begins");
        let sign = format!(
            "FAKE_CLAUDE_DEAF=1 FAKE_CLAUDE_OWN_SIGN='{}'",
            begins.display()
        );
        let mut env = env_with(&report, &short("Yours."), &sign).await;
        let (mut c, pid, first) = begin(&env).await;
        end(&env, "a1");
        c.wait_event(
            |e| matches!(e, Event::AgentUpdated { agent } if agent.status == AgentStatus::Done),
        )
        .await;
        let two = c.start(first, "the second one").await.unwrap();
        std::fs::write(&begins, "").unwrap();
        let two = two["assistant_node"]["id"].as_i64().unwrap();
        assert_eq!(c.control_request().await.node_id, two);
        if restart {
            drop(c);
            env.restart().await;
            c = env.client().await;
            c.call("events.subscribe", json!({"project_id": pid})).await;
        } else {
            c.call("turn.cancel", json!({"node_id": two})).await;
            c.finished(two).await;
        }
        let nodes = c.nodes(pid).await;
        let reply = nodes.iter().find(|n| n.id == two).unwrap();
        assert_eq!(reply.content.text, "The report.", "restart: {restart}");
        c.turn(two, "the third one").await;
        let told = last_stdin(&env);
        for once in ["the second one", "The report.", "the third one"] {
            let times = told.matches(once).count();
            assert_eq!(times, 1, "restart: {restart}: {once}: {told}");
        }
        assert_eq!(spawns(&env), 2);
        assert!(!env.argv(1).contains("--resume"), "{}", env.argv(1));
    }
}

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

#[tokio::test]
async fn a_report_that_was_not_told_goes_with_the_next_message() {
    for dies in [false, true] {
        let delay = if dies {
            "FAKE_CLAUDE_OWN_DELAY_MS=60000"
        } else {
            ""
        };
        let env = env_with(&asking(), &short("Yours."), delay).await;
        let mut c = env.client().await;
        let (pid, root) = c.setup(&env.proj()).await;
        let mode = |m: &str| json!({"node_id": root, "mode": m});
        c.call("chat.set_mode", mode("bypass")).await;
        let first = c.turn(root, "start").await;
        if !dies {
            c.call("chat.set_mode", mode("auto")).await;
        }
        let mut ended = async |call: &str, status: AgentStatus| {
            let is = |e: &Event| matches!(e, Event::AgentUpdated { agent } if agent.tool_call_id == call && agent.status == status);
            let Event::AgentUpdated { agent } = c.wait_event(is).await else {
                unreachable!()
            };
            agent
        };
        end(&env, "a1");
        let agent = ended("toolu_a1", AgentStatus::Done).await;
        assert_eq!(agent.answer.as_deref(), Some("Found by a1."));
        if dies {
            send_signal(fake_pids(&env)[0] as i32, libc::SIGKILL);
        }
        ended("toolu_a2", AgentStatus::Stopped).await;

        let second = c.turn(first, "go on").await;
        let third = c.turn(second, "and on").await;
        let nodes = c.nodes(pid).await;
        assert!(nodes.iter().all(|n| !n.content.woken));
        let notes = |reply: i64| -> Vec<String> {
            let of = |id: i64| nodes.iter().find(|n| n.id == id).unwrap();
            let message = of(of(reply).parent_id.unwrap());
            (message.content.attachments.iter().map(|a| a.name.clone())).collect()
        };
        assert_eq!(notes(second), ["Agent \u{201c}Job a1\u{201d} finished"]);
        assert_eq!(notes(third), [""; 0]);
        let log = env.log();
        let sent = log.lines().filter(|l| l.contains(r#""type":"user""#));
        let heard: Vec<&str> = sent.filter(|l| l.contains("Found by a1.")).collect();
        assert_eq!(heard.len(), 1, "{log}");
        assert!(heard[0].contains("go on"));
    }
}

#[tokio::test]
async fn a_report_whose_turn_crashed_goes_with_the_next_message() {
    let env = env(&[init_line(), says("It has")], &short("Yours.")).await;
    let (mut c, pid, _) = begin(&env).await;
    end(&env, "a1");
    let message = woken(&mut c).await;
    let reply = reply_to(&mut c, &message).await;
    c.finished(reply.id).await;
    let next = c.turn(reply.id, "go on").await;
    let nodes = c.nodes(pid).await;
    let of = |id: i64| nodes.iter().find(|n| n.id == id).unwrap();
    assert_eq!(of(reply.id).content.end, Some(EndReason::Crashed));
    let attached = &of(of(next).parent_id.unwrap()).content.attachments;
    let names: Vec<&str> = attached.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["Agent \u{201c}Job a1\u{201d} finished"]);
    let log = env.log();
    let mut sent = (log.lines()).filter(|l| l.contains(r#""type":"user""#) && l.contains("go on"));
    assert!(sent.next_back().unwrap().contains("Found by a1."));
}

#[tokio::test]
async fn the_last_agents_report_is_interrupted_when_bypass_was_taken_back() {
    let env = env_with(&asking(), &short("Yours."), "FAKE_CLAUDE_HANDBACK=1").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let mode = |m: &str| json!({"node_id": root, "mode": m});
    c.call("chat.set_mode", mode("bypass")).await;
    c.turn(root, "start").await;
    end(&env, "a1");
    let reply = allowed(&mut c).await;
    let cost = (c.nodes(pid).await.last().unwrap()).content.cost_usd;
    c.call("chat.set_mode", mode("auto")).await;
    let before = c.nodes(pid).await.len();
    end(&env, "a2");
    c.wait_event(|e| matches!(e, Event::NodeUpdated { node } if node.id == reply.id && node.content.cost_usd > cost))
        .await;
    assert_eq!(interrupts(&env), 1);
    assert_eq!(c.nodes(pid).await.len(), before);
}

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
