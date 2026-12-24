use crate::harness::*;
use crate::spawned::{agents, chat_of};
use clerse_protocol::{CUT_MARK, Event, Node, ToolCall, ToolKind};
use serde_json::{Value, json};

fn said(kind: &str, parent: Option<&str>, block: Value) -> String {
    json!({"type": kind, "parent_tool_use_id": parent, "message": {"content": [block]}}).to_string()
}

fn call(parent: Option<&str>, id: &str, name: &str, output: &str) -> [String; 2] {
    let input = json!({"file_path": "/p/a.rs", "command": "make", "description": "d",
        "prompt": "p"});
    let use_it = json!({"type": "tool_use", "id": id, "name": name, "input": input});
    let result = json!({"type": "tool_result", "tool_use_id": id, "content": output});
    [
        said("assistant", parent, use_it),
        said("user", parent, result),
    ]
}

fn numbered(lines: std::ops::RangeInclusive<usize>) -> String {
    let line = |n| format!("{n}\tlet value_{n} = compute({n}); // {}", "x".repeat(70));
    lines.map(line).collect::<Vec<_>>().join("\n")
}

async fn whole(c: &mut Client, node: i64, call: &str) -> Result<String, (String, String)> {
    let params = json!({"node_id": node, "tool_use_id": call});
    let answer = c.try_call("tool.output", params).await?;
    Ok(answer["text"].as_str().unwrap().to_owned())
}

fn tool<'a>(node: &'a Node, id: &str) -> &'a ToolCall {
    node.content.tools.iter().find(|t| t.id == id).unwrap()
}

fn rows(env: &Env) -> Vec<(i64, String)> {
    let db = rusqlite::Connection::open(env.dir.path().join("data/clerse.db")).unwrap();
    let mut stmt = db
        .prepare("SELECT node_id, tool_call_id FROM tool_outputs ORDER BY rowid")
        .unwrap();
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    rows.collect::<Result<_, _>>().unwrap()
}

#[tokio::test]
async fn a_long_output_is_read_whole_and_a_short_one_is_stored_once() {
    let (read, short) = (numbered(41..=130), numbered(1..=20));
    let ran = format!("FIRST\n{}LAST", "line\n".repeat(2000));
    let huge = "y".repeat(3 << 20);
    let mut lines = vec![init_line()];
    lines.extend(call(None, "read", "Read", &read));
    lines.extend(call(None, "short", "Read", &short));
    lines.extend(call(None, "ran", "Bash", &ran));
    lines.extend(call(None, "huge", "Read", &huge));
    lines.push(result_line("done"));
    let mut env = Env::synthetic(&lines).await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let started = c
        .call("turn.send", json!({"node_id": root, "prompt": "go"}))
        .await;
    let reply = started["assistant_node"]["id"].as_i64().unwrap();
    let mut told = vec![];
    while told.len() < 4 {
        let ev = c.wait_event(|e| matches!(e, Event::ToolResult { .. }));
        if let Event::ToolResult {
            content, has_more, ..
        } = ev.await
        {
            told.push((content, has_more));
        }
    }
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == reply))
        .await;

    for restarted in [false, true] {
        if restarted {
            env.restart().await;
            c = env.client().await;
        }
        let nodes = c.nodes(pid).await;
        let node = nodes.iter().find(|n| n.id == reply).unwrap();
        let shown = (node.content.tools.iter()).map(|t| (t.result.clone().unwrap(), t.has_more));
        assert_eq!(shown.collect::<Vec<_>>(), told);
        for id in ["read", "ran", "huge"] {
            let t = tool(node, id);
            let result = t.result.as_ref().unwrap();
            assert!(t.has_more && result.len() <= 4096 && result.contains(CUT_MARK));
        }
        let t = tool(node, "short");
        assert_eq!((t.result.as_ref(), t.has_more), (Some(&short), false));

        assert_eq!(whole(&mut c, reply, "read").await.unwrap(), read);
        assert_eq!(whole(&mut c, reply, "ran").await.unwrap(), ran);
        let cut = whole(&mut c, reply, "huge").await.unwrap();
        assert!(cut.len() <= 1 << 20 && cut.ends_with(&format!("y\n{CUT_MARK}")));
        for (node, call) in [
            (reply, "short"),
            (reply, "nope"),
            (root, "read"),
            (99, "read"),
        ] {
            let (code, message) = whole(&mut c, node, call).await.unwrap_err();
            assert_eq!(code, "not_found");
            assert!(message.contains(call), "{message}");
        }
    }
    let kept = ["read", "ran", "huge"].map(|call| (reply, call.to_owned()));
    assert_eq!(rows(&env), kept);
}

#[tokio::test]
async fn an_agents_long_read_is_whole_in_a_branch_and_for_a_view_after_its_end() {
    let read = numbered(1..=90);
    let mut lines = vec![init_line()];
    let [spawn, over] = call(None, "a", "Agent", "found it");
    lines.push(spawn);
    lines.push(
        json!({"type": "system", "subtype": "task_started", "task_id": "t-a", "tool_use_id": "a",
            "description": "d", "task_type": "local_agent"})
        .to_string(),
    );
    lines.extend(call(Some("a"), "read", "Read", &read));
    lines.push(over);
    lines.push(result_line("done"));
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str, lines: &[String]| {
        let path = dir.path().join(name);
        std::fs::write(&path, lines.join("\n")).unwrap();
        path.to_str().unwrap().to_owned()
    };
    let first = file("first.ndjson", &[init_line(), result_line("hello")]);
    let resumed = format!(
        "FAKE_CLAUDE_RESUMED_FIXTURE='{}'",
        file("resumed.ndjson", &lines)
    );
    let env = Env::build(dir, &first, &resumed).await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "go").await;
    let branch = json!({"project_id": pid, "parent_id": reply});
    let branch = c.call("branch.create", branch).await["id"]
        .as_i64()
        .unwrap();
    let in_branch = c.turn(branch, "go on").await;
    let agent = agents(&mut c, root).await.remove(0);
    assert_eq!(agent.parent_node_id, in_branch);
    let chat = chat_of(&mut c, agent.id).await;
    let run = chat.last().unwrap();
    assert!(tool(run, "read").has_more);
    assert_eq!(tool(run, "read").kind, ToolKind::Read);
    assert_eq!(whole(&mut c, run.id, "read").await.unwrap(), read);

    let item = json!({"kind": "file", "title": "a.rs", "node_id": run.id, "tool_use_id": "read"});
    let made = json!({"project_id": pid, "node_id": branch, "item": item});
    let view = c.call("view.create", made).await;
    assert_eq!(view["calls"][0]["has_more"], true);
    c.call("node.delete", json!({"node_id": branch})).await;
    assert_eq!(whole(&mut c, run.id, "read").await.unwrap(), read);
}

#[tokio::test]
async fn what_claude_is_sent_has_the_short_output_only() {
    let read = numbered(1..=90);
    let mut lines = vec![init_line()];
    lines.extend(call(None, "read", "Read", &read));
    lines.push(result_line("done"));
    let env = Env::synthetic(&lines).await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "go").await;
    let other = c.call("branch.create", json!({"project_id": pid})).await;
    let other = other["id"].as_i64().unwrap();
    let item = json!({"kind": "file", "title": "a.rs", "node_id": reply, "tool_use_id": "read"});
    let linked = json!({"project_id": pid, "node_id": reply, "linked_id": other, "item": item});
    c.call("view.create", linked).await;
    c.turn(other, "look").await;
    let sent = last_stdin(&env);
    assert!(
        sent.contains("value_1 ") && sent.contains(CUT_MARK),
        "{sent}"
    );
    assert!(!sent.contains("value_90 "), "{sent}");
    assert!(sent.len() < 6000, "{}", sent.len());
}
