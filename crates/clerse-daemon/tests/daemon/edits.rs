use crate::harness::*;
use clerse_protocol::Event;
use serde_json::{Value, json};

const FIRST_PART: usize = 64 * 1024;
const MOST_KEPT: usize = 8 * 1024 * 1024;

fn call(id: &str, patch: &Value) -> [String; 2] {
    let input = json!({"file_path": "/p/a.rs", "old_string": "a", "new_string": "b",
        "replace_all": true});
    let use_it = json!({"type": "tool_use", "id": id, "name": "Edit", "input": input});
    let result = json!({"type": "tool_result", "tool_use_id": id, "content": "ok"});
    [
        json!({"type": "assistant", "parent_tool_use_id": null,
            "message": {"content": [use_it]}})
        .to_string(),
        json!({"type": "user", "parent_tool_use_id": null, "message": {"content": [result]},
            "tool_use_result": {"filePath": "/p/a.rs", "structuredPatch": patch}})
        .to_string(),
    ]
}

fn hunks(bytes: usize) -> Vec<(u32, Vec<String>)> {
    let line = |sign: char, n: usize| format!("{sign}{n:0>99}");
    let mut all: Vec<_> = (0..bytes / 500)
        .map(|n| {
            let lines = ['-', '-', '+', '+', '+'].map(|sign| line(sign, n));
            (n as u32 * 40 + 1, lines.to_vec())
        })
        .collect();
    let rest = bytes % 500;
    if rest > 0 {
        all.push((1_000_000, vec![format!("+{}", "r".repeat(rest - 1))]));
    }
    all
}

fn claudes(hunks: &[(u32, Vec<String>)]) -> Value {
    let hunk = |(at, lines): &(u32, Vec<String>)| json!({"oldStart": at, "oldLines": 2, "newStart": at + 1, "newLines": 3, "lines": lines});
    hunks.iter().map(hunk).collect()
}

fn ours(hunks: &[(u32, Vec<String>)]) -> Value {
    let hunk = |(at, lines): &(u32, Vec<String>)| json!({"old_start": at, "new_start": at + 1, "lines": lines});
    hunks.iter().map(hunk).collect()
}

fn lines(hunks: &Value) -> Vec<&str> {
    (hunks.as_array().into_iter().flatten())
        .flat_map(|h| h["lines"].as_array().unwrap())
        .map(|l| l.as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn a_big_edit_is_told_by_its_first_part_and_comes_whole_when_asked_for() {
    let one_hunk = |n: usize| vec![(1, (0..n).map(|i| format!("+{i:0>99}")).collect())];
    let edits = [
        ("under", hunks(FIRST_PART), None),
        ("over", hunks(FIRST_PART + 1), Some(true)),
        ("one", one_hunk(2000), Some(true)),
        (
            "line",
            vec![(1, vec!["+".repeat(FIRST_PART + 1)])],
            Some(true),
        ),
        ("most", hunks(MOST_KEPT), Some(true)),
        ("beyond", hunks(MOST_KEPT + 1), Some(false)),
    ];
    let mut sent = vec![init_line()];
    for (id, hunks, _) in &edits {
        sent.extend(call(id, &claudes(hunks)));
    }
    sent.push(result_line("done"));
    let mut env = Env::synthetic(&sent).await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let started = c
        .call("turn.send", json!({"node_id": root, "prompt": "go"}))
        .await;
    let reply = started["assistant_node"]["id"].as_i64().unwrap();
    let mut told = vec![];
    while told.len() < edits.len() {
        let ev = c.wait_event(|e| matches!(e, Event::ToolResult { .. }));
        if let Event::ToolResult { files, .. } = ev.await {
            told.push(serde_json::to_value(files).unwrap());
        }
    }
    c.finished(reply).await;

    for restarted in [false, true] {
        if restarted {
            env.restart().await;
            c = env.client().await;
        }
        let list = c.call("node.list", json!({"project_id": pid})).await;
        let size = list.to_string().len();
        assert!(size < 2 * edits.len() * FIRST_PART, "{size} bytes are sent");
        let nodes = list.as_array().unwrap();
        let node = nodes.iter().find(|n| n["id"] == reply).unwrap();
        for (at, (id, hunks, kept)) in edits.iter().enumerate() {
            let tool = &node["content"]["tools"][at];
            assert_eq!(tool["id"], *id);
            assert_eq!(tool["files"], told[at], "{id}: the event said the same");
            let file = &tool["files"][0];
            let whole = ours(hunks);
            let params = json!({"node_id": reply, "tool_use_id": id});
            let asked = c.try_call("tool.output", params).await;
            let Some(kept) = kept else {
                assert_eq!(file, &json!({"path": "/p/a.rs", "hunks": whole}));
                assert_eq!(tool.get("has_more"), None);
                assert_eq!(asked.unwrap_err().0, "not_found");
                continue;
            };

            let (part, all) = (lines(&file["hunks"]), lines(&whole));
            let bytes = part.iter().map(|l| l.len()).sum::<usize>();
            assert!(all.starts_with(&part), "{id}: whole lines from the start");
            assert!(bytes <= FIRST_PART, "{id}: {bytes}");
            let next = all[part.len()].len();
            assert!(bytes + next > FIRST_PART, "{id}: {bytes}, no room for more");
            let count = |sign| all.iter().filter(|l| l.starts_with(sign)).count();
            let size = json!({"added": count('+'), "removed": count('-'), "places": hunks.len()});
            let cut = json!({"kind": "first_part", "size": size, "kept": kept});
            assert_eq!(file["cut"], cut, "{id}");

            assert_eq!(tool.get("has_more").is_some(), *kept, "{id}");
            if *kept {
                let asked = asked.unwrap();
                assert_eq!(asked["text"], "ok");
                let same = asked["files"] == json!([{"path": "/p/a.rs", "hunks": whole}]);
                assert!(same, "{id}: what Claude sent");
            } else {
                assert_eq!(asked.unwrap_err().0, "not_found");
            }
        }
    }
}

#[tokio::test]
async fn an_edit_that_cannot_be_read_says_so() {
    let odd = [
        ("no lines", json!([{"oldStart": 1, "newStart": 1}])),
        ("no list", json!({"oldStart": 1})),
        (
            "a number",
            json!([{"oldStart": 1, "newStart": 1, "lines": [7]}]),
        ),
    ];
    let mut sent = vec![init_line()];
    for (id, patch) in &odd {
        sent.extend(call(id, patch));
    }
    sent.extend(call("new file", &json!([])));
    sent.push(result_line("done"));
    let env = Env::synthetic(&sent).await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "go").await;
    let list = c.call("node.list", json!({"project_id": pid})).await;
    let nodes = list.as_array().unwrap();
    let node = nodes.iter().find(|n| n["id"] == reply).unwrap();
    let tools = node["content"]["tools"].as_array().unwrap();
    let (new, unread) = tools.split_last().unwrap();
    for tool in unread {
        let file = json!([{"path": "/p/a.rs", "cut": {"kind": "unreadable"}}]);
        assert_eq!(tool["files"], file, "{}", tool["id"]);
        assert_eq!(tool.get("has_more"), None);
    }
    assert_eq!(new["files"], json!([{"path": "/p/a.rs"}]));
}
