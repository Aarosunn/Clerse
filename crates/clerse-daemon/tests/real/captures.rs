//! Records the CLI behaviour the daemon relies on (`dev/fixtures/claude/README.md`: what each one showed):
//! `CLERSE_REAL=1 cargo test -p clerse-daemon --test real <name> -- --ignored --nocapture`.
//! A capture prints the facts it was made for and asserts only what makes its fixture usable.

use crate::client::run_daemon;
use crate::record::{self, Direct, DirectTurn, chat_args};
use crate::run::{DEFAULT_MODEL, RealRun};
use clerse_protocol::NodeStatus;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

const LONG_TURN: Duration = Duration::from_secs(300);
const TURN: Duration = Duration::from_secs(180);
const PROBE: Duration = Duration::from_secs(60);

fn inits(text: &str) -> Vec<Value> {
    text.lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| v["type"] == "system" && v["subtype"] == "init")
        .collect()
}

fn fact(what: &str, value: impl std::fmt::Debug) {
    eprintln!("fact: {what}: {value:?}");
}

#[tokio::test]
#[ignore = "real tier: spends quota, needs CLERSE_REAL=1"]
async fn real_capture_subagent() {
    let Some(run) = RealRun::start("real_capture_subagent", 1) else {
        return;
    };
    let proj = record::project(&run);
    std::fs::write(proj.join("a.txt"), "alpha\n").unwrap();
    std::fs::write(proj.join("b.txt"), "bravo\n").unwrap();
    let (daemon, mut c) = run_daemon(&run).await;
    let (_, root) = c.new_chat(&proj).await;
    let prompt = "Use the Task tool exactly once, with subagent_type \"general-purpose\" and \
        model \"haiku\", giving the subagent this task: \"First create one task with TaskCreate \
        (subject: read files). Then list the files in the current directory with Glob, read a.txt \
        and b.txt with Read, mark the task completed with TaskUpdate, and answer with the first \
        line of each file.\" Use no other tool yourself. Then reply with the subagent's answer \
        in one line.";
    let reply = c.send(root, prompt).await;
    let reply = c.ended(reply, LONG_TURN).await;
    daemon.shutdown().await;
    let saved = record::save(&run, 1, "subagent");
    run.record();

    let text = saved.unwrap_or_else(|e| panic!("{e}"));
    let reply = reply.unwrap_or_else(|| panic!("the turn did not end within {LONG_TURN:?}"));
    fact("reply", (&reply.status, &reply.content.text));
    let sub: Vec<Value> = text
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| !v["parent_tool_use_id"].is_null())
        .collect();
    let kinds: Vec<String> = sub
        .iter()
        .map(|v| format!("{}:{}", v["type"], v["subtype"]))
        .collect();
    fact("lines with a parent_tool_use_id (type:subtype)", &kinds);
    let models: Vec<&Value> = sub.iter().map(|v| &v["message"]["model"]).collect();
    fact("subagent message models", models);
    let tools: Vec<&Value> = sub
        .iter()
        .flat_map(|v| v["message"]["content"].as_array().into_iter().flatten())
        .filter(|b| b["type"] == "tool_use")
        .map(|b| &b["name"])
        .collect();
    fact("subagent tool calls", tools);
    assert_eq!(reply.status, NodeStatus::Done, "{reply:?}");
    assert!(!sub.is_empty(), "no line has a parent_tool_use_id");
}

fn of_agents(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter_map(|v| {
            let parent = v["parent_tool_use_id"].as_str()?;
            Some(format!("{} {parent}", v["type"].as_str()?))
        })
        .collect()
}

#[tokio::test]
#[ignore = "real tier: spends quota, needs CLERSE_REAL=1"]
async fn real_capture_background_agent() {
    let Some(run) = RealRun::start("real_capture_background_agent", 1) else {
        return;
    };
    let proj = record::project(&run);
    let mut chat = Direct::spawn(&run, &proj, &chat_args("auto", run.model()));
    chat.send(
        "Start one general-purpose agent on haiku with run_in_background true; it runs `sleep 20`, \
         then answers DONE. Reply STARTED at once, without waiting.",
    )
    .await;
    let first = chat.turn(TURN).await;
    let by_itself = chat.turn(PROBE).await;
    chat.close().await;
    let saved = record::save(&run, 1, "agent_background");
    run.record();

    let text = saved.unwrap_or_else(|e| panic!("{e}"));
    fact("first result", first.result.map(|r| r["result"].clone()));
    fact("asked", (&first.asked, &by_itself.asked));
    fact(
        "a turn of its own",
        by_itself.result.map(|r| r["origin"].clone()),
    );
    fact("agents' lines", of_agents(&text));
    assert!(first.ended, "the turn did not end");
    assert!(!of_agents(&text).is_empty(), "no line of an agent");
}

#[tokio::test]
#[ignore = "real tier: spends quota, needs CLERSE_REAL=1"]
async fn real_capture_not_logged_in() {
    let Some(run) = RealRun::start("real_capture_not_logged_in", 1) else {
        return;
    };
    let proj = record::project(&run);
    let folder = proj.join("no-login");
    std::fs::create_dir(&folder).unwrap();
    let mut chat = Direct::spawn_in(&run, &proj, &chat_args("auto", run.model()), &folder);
    chat.send("Reply with OK.").await;
    let turn = chat.turn(PROBE).await;
    chat.close().await;
    let saved = record::save(&run, 1, "not_logged_in");
    run.record();

    let text = saved.unwrap_or_else(|e| panic!("{e}"));
    let result = turn.result.unwrap_or_else(|| panic!("no result: {text}"));
    fact("result", &result["result"]);
    fact("api_error_status", &result["api_error_status"]);
    fact("total_cost_usd", &result["total_cost_usd"]);
    assert_eq!(result["is_error"], true, "it had a login: {result}");
}

#[tokio::test]
#[ignore = "real tier: spends quota, needs CLERSE_REAL=1"]
async fn real_capture_agent_of_an_agent() {
    let Some(run) = RealRun::start("real_capture_agent_of_an_agent", 1) else {
        return;
    };
    let proj = record::project(&run);
    let mut chat = Direct::spawn(&run, &proj, &chat_args("auto", run.model()));
    chat.send(
        "Start one general-purpose agent on haiku; tell it to start its own general-purpose agent \
         on haiku that answers what 12*13 is, and to repeat that answer.",
    )
    .await;
    let turn = chat.turn(LONG_TURN).await;
    chat.close().await;
    let saved = record::save(&run, 1, "agent_nested");
    run.record();

    let text = saved.unwrap_or_else(|e| panic!("{e}"));
    fact("result", turn.result.map(|r| r["result"].clone()));
    fact("asked", &turn.asked);
    fact("agents' lines", of_agents(&text));
    assert!(turn.ended, "the turn did not end");
    assert!(!of_agents(&text).is_empty(), "no line of an agent");
}

#[tokio::test]
#[ignore = "real tier: spends quota, needs CLERSE_REAL=1"]
async fn real_capture_permission_mode_auto() {
    let Some(run) = RealRun::start("real_capture_permission_mode_auto", 1) else {
        return;
    };
    let proj = record::project(&run);
    let mut p = Direct::spawn(&run, &proj, &chat_args("auto", run.model()));
    p.send(
        "Use the Write tool to create probe.txt in the current directory containing exactly the \
         word probe. Then use the Bash tool to run: cat probe.txt. Then reply with exactly DONE.",
    )
    .await;
    let turn = p.turn(TURN).await;
    p.close().await;
    let written = std::fs::read_to_string(proj.join("probe.txt")).ok();
    let saved = record::save(&run, 1, "mode_auto");
    run.record();

    let text = saved.unwrap_or_else(|e| panic!("{e}"));
    let init = inits(&text);
    fact(
        "init permissionMode",
        init.first().map(|i| &i["permissionMode"]),
    );
    fact("control requests (all denied)", &turn.asked);
    fact("probe.txt afterwards", &written);
    fact("result", turn.result.as_ref().map(|r| &r["result"]));
    assert!(turn.ended, "no result within {TURN:?}");
    assert_eq!(init.len(), 1);
}

#[tokio::test]
#[ignore = "real tier: spends quota, needs CLERSE_REAL=1"]
async fn real_capture_permission_mode_plan() {
    let Some(run) = RealRun::start("real_capture_permission_mode_plan", 1) else {
        return;
    };
    let proj = record::project(&run);
    let mut p = Direct::spawn(&run, &proj, &chat_args("plan", run.model()));
    p.send("Reply with exactly the word OK and nothing else.")
        .await;
    let turn = p.turn(TURN).await;
    p.close().await;
    let saved = record::save(&run, 1, "mode_plan");
    run.record();

    let text = saved.unwrap_or_else(|e| panic!("{e}"));
    let init = inits(&text);
    fact(
        "init permissionMode",
        init.first().map(|i| &i["permissionMode"]),
    );
    fact("result", turn.result.as_ref().map(|r| &r["result"]));
    assert!(turn.ended, "no result within {TURN:?}");
    assert_eq!(init.len(), 1);
}

fn transcripts_dir(proj: &Path) -> PathBuf {
    let key: String = proj
        .to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let base = std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|s| !s.is_empty())
        .map_or_else(
            || {
                PathBuf::from(std::env::var_os("HOME").expect("find Claude's config directory"))
                    .join(".claude")
            },
            PathBuf::from,
        );
    base.join("projects").join(key)
}

fn transcripts(proj: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(transcripts_dir(proj))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[derive(Debug, Default)]
struct TranscriptDelta {
    total_lines: usize,
    new_lines: usize,
    row_types: Vec<String>,
    first_new_uuid: Option<String>,
    first_new_parent: Option<String>,
    parent_matches_prev_last: bool,
    last_uuid: Option<String>,
    entrypoints: BTreeSet<String>,
    name_rows: Vec<(String, Vec<String>, Option<String>)>,
}

fn inspect_transcript_delta(
    proj: &Path,
    session_id: &str,
    prev_lines: usize,
    prev_last_uuid: Option<&str>,
) -> TranscriptDelta {
    let path = transcripts_dir(proj).join(format!("{session_id}.jsonl"));
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return TranscriptDelta::default(),
        Err(e) => panic!("cannot read the capture transcript: {e}"),
    };
    let lines: Vec<&str> = text.lines().collect();
    let mut out = TranscriptDelta {
        total_lines: lines.len(),
        new_lines: lines.len().saturating_sub(prev_lines),
        ..Default::default()
    };
    for (index, line) in lines.iter().enumerate().skip(prev_lines) {
        let v = serde_json::from_str::<Value>(line)
            .unwrap_or_else(|e| panic!("capture transcript line {}: {e}", index + 1));
        let kind = v["type"].as_str().unwrap_or("?");
        let label = match v["subtype"].as_str() {
            Some(sub) => format!("{kind}:{sub}"),
            None => kind.to_owned(),
        };
        out.row_types.push(label.clone());
        if kind == "session-owner" {
            continue;
        }
        if let Some(ep) = v["entrypoint"].as_str() {
            out.entrypoints.insert(ep.to_owned());
        }
        if let Some(uuid) = v["uuid"].as_str() {
            if out.first_new_uuid.is_none() {
                out.first_new_uuid = Some(uuid.to_owned());
                out.first_new_parent = v["parentUuid"].as_str().map(str::to_owned);
                out.parent_matches_prev_last =
                    prev_last_uuid.is_some() && out.first_new_parent.as_deref() == prev_last_uuid;
            }
            out.last_uuid = Some(uuid.to_owned());
        }
        if let Some(obj) = v.as_object() {
            let mut matched_keys = Vec::new();
            let mut matched_val = None;
            for (k, val) in obj {
                let s = val.as_str();
                if matches!(s, Some("First name" | "br-First name")) {
                    matched_keys.push(k.clone());
                    matched_val = s.map(str::to_owned);
                } else if k.to_ascii_lowercase().contains("title")
                    || k.to_ascii_lowercase().contains("name")
                {
                    matched_keys.push(k.clone());
                }
            }
            if !matched_keys.is_empty() || kind.contains("title") || kind.contains("name") {
                matched_keys.sort();
                out.name_rows.push((label, matched_keys, matched_val));
            }
        }
    }
    out
}

fn plain_resume_args(model: &str, session_id: &str) -> Vec<String> {
    [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--model",
        model,
        "--resume",
        session_id,
    ]
    .map(str::to_owned)
    .to_vec()
}

fn cost_summary(turn: &DirectTurn) -> Option<(Value, Value, Value)> {
    let r = turn.result.as_ref()?;
    let since: Value = r["model_usage_since_last_result"]
        .as_object()
        .map_or(Value::Null, |m| {
            m.iter()
                .map(|(k, v)| (k.clone(), v["costUSD"].clone()))
                .collect()
        });
    let usage: Value = r["modelUsage"].as_object().map_or(Value::Null, |m| {
        m.iter()
            .map(|(k, v)| (k.clone(), v["costUSD"].clone()))
            .collect()
    });
    Some((r["total_cost_usd"].clone(), since, usage))
}

fn session_of(turn: &DirectTurn) -> Option<String> {
    turn.result.as_ref()?["session_id"]
        .as_str()
        .map(str::to_owned)
}

#[tokio::test]
#[ignore = "real tier: spends quota, needs CLERSE_REAL=1"]
async fn real_capture_fresh_session_and_clear() {
    let Some(run) = RealRun::start("real_capture_fresh_session_and_clear", 3) else {
        return;
    };
    let proj = record::project(&run);
    let question = "What code word did I ask you to remember? Reply with just the word, or NONE \
                    if you do not know.";
    let args = chat_args("manual", run.model());

    let mut first = Direct::spawn(&run, &proj, &args);
    first
        .send("Remember the code word PINEAPPLE. Reply with exactly OK.")
        .await;
    let t1 = first.turn(TURN).await;
    let before = transcripts(&proj);
    first.send("/clear").await;
    let cleared = first.turn(PROBE).await;
    let after = transcripts(&proj);
    first.send(question).await;
    let t3 = first.turn(TURN).await;
    first.close().await;

    let s1 = session_of(&t1);
    let mut resumed_args = args.clone();
    if let Some(s1) = &s1 {
        resumed_args.extend(["--resume".into(), s1.clone(), "--fork-session".into()]);
    }
    let mut fork = Direct::spawn(&run, &proj, &resumed_args);
    fork.send(question).await;
    let t4 = fork.turn(TURN).await;
    fork.close().await;

    let mut fresh = Direct::spawn(&run, &proj, &args);
    fresh.send(question).await;
    let t5 = fresh.turn(TURN).await;
    fresh.close().await;

    let saved = [
        record::save(&run, 1, "session_clear"),
        record::save(&run, 2, "session_resumed"),
        record::save(&run, 3, "session_fresh"),
    ];
    run.record();

    let [clear, resumed, fresh_text] = saved.map(|s| s.unwrap_or_else(|e| panic!("{e}")));
    fact("first session", &s1);
    fact(
        "/clear: result line",
        cleared
            .result
            .as_ref()
            .map(|r| (&r["subtype"], &r["result"])),
    );
    fact("/clear: control requests", &cleared.asked);
    fact("transcripts before /clear", &before);
    fact("transcripts after /clear", &after);
    fact(
        "after /clear: answer, session",
        (t3.result.as_ref().map(|r| &r["result"]), session_of(&t3)),
    );
    fact(
        "resumed: answer, session",
        (t4.result.as_ref().map(|r| &r["result"]), session_of(&t4)),
    );
    fact(
        "fresh: answer, session",
        (t5.result.as_ref().map(|r| &r["result"]), session_of(&t5)),
    );
    for (name, text) in [
        ("clear", &clear),
        ("resumed", &resumed),
        ("fresh", &fresh_text),
    ] {
        let ids: Vec<Value> = inits(text)
            .into_iter()
            .map(|i| i["session_id"].clone())
            .collect();
        fact(&format!("{name}: init session ids"), ids);
    }
    assert!(
        t1.ended && t3.ended && t4.ended && t5.ended,
        "a turn did not end"
    );
}

#[tokio::test]
#[ignore = "real tier: spends quota, needs CLERSE_REAL=1"]
async fn real_capture_resume_in_place() {
    let Some(run) = RealRun::start_with("real_capture_resume_in_place", 4, DEFAULT_MODEL) else {
        return;
    };
    let proj = record::project(&run);
    let base_args = chat_args("auto", run.model());

    let files_before_1 = transcripts(&proj);
    let mut step1_args = base_args.clone();
    step1_args.extend(["--name".into(), "First name".into()]);
    let mut p1 = Direct::spawn(&run, &proj, &step1_args);
    p1.send("Remember the code word PINEAPPLE. Reply with exactly OK.")
        .await;
    let t1 = p1.turn(TURN).await;
    p1.close().await;
    let files_after_1 = transcripts(&proj);
    let id = session_of(&t1).expect("first turn must report a session id to resume");
    assert!(
        !id.is_empty() && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'),
        "first turn reported an invalid session id"
    );
    let d1 = inspect_transcript_delta(&proj, &id, 0, None);

    let files_before_2 = transcripts(&proj);
    let mut step2_args = base_args.clone();
    step2_args.extend([
        "--resume".into(),
        id.clone(),
        "--name".into(),
        "br-First name".into(),
    ]);
    let mut p2 = Direct::spawn(&run, &proj, &step2_args);
    p2.send("Also remember the code word BANANA. Reply with exactly OK.")
        .await;
    let t2 = p2.turn(TURN).await;
    p2.close().await;
    let files_after_2 = transcripts(&proj);
    let d2 = inspect_transcript_delta(&proj, &id, d1.total_lines, d1.last_uuid.as_deref());

    let files_before_3 = transcripts(&proj);
    let step3_args = plain_resume_args(run.model(), &id);
    let mut p3 = Direct::spawn(&run, &proj, &step3_args);
    p3.send(
        "What two code words did I ask you to remember? Also remember the code word CHERRY. \
         Reply with just the two words and OK.",
    )
    .await;
    let t3 = p3.turn(TURN).await;
    p3.close().await;
    let files_after_3 = transcripts(&proj);
    let prev_uuid_3 = d2.last_uuid.as_deref().or(d1.last_uuid.as_deref());
    let d3 = inspect_transcript_delta(&proj, &id, d2.total_lines, prev_uuid_3);

    let files_before_4 = transcripts(&proj);
    let mut step4_args = base_args;
    step4_args.extend(["--resume".into(), id.clone()]);
    let mut p4 = Direct::spawn(&run, &proj, &step4_args);
    p4.send("What three code words did I ask you to remember? Reply with just the three words.")
        .await;
    let t4 = p4.turn(TURN).await;
    p4.close().await;
    let files_after_4 = transcripts(&proj);
    let prev_uuid_4 = d3.last_uuid.as_deref().or(prev_uuid_3);
    let d4 = inspect_transcript_delta(&proj, &id, d3.total_lines, prev_uuid_4);

    let [f1, f2, f3, f4] = [1, 2, 3, 4].map(|step| {
        std::fs::read_to_string(run.dir().join(format!("claude-{step}.ndjson")))
            .unwrap_or_else(|e| panic!("cannot read step {step} output: {e}"))
    });
    run.record();

    let steps = [
        ("step1", &f1, &t1, &files_before_1, &files_after_1, &d1),
        ("step2", &f2, &t2, &files_before_2, &files_after_2, &d2),
        ("step3", &f3, &t3, &files_before_3, &files_after_3, &d3),
        ("step4", &f4, &t4, &files_before_4, &files_after_4, &d4),
    ];
    for (label, text, turn, before, after, delta) in steps {
        let init_ids: Vec<Value> = inits(text)
            .into_iter()
            .map(|i| i["session_id"].clone())
            .collect();
        let cli_ver = inits(text)
            .first()
            .map(|i| i["claude_code_version"].clone());
        fact(&format!("{label}: cli_version"), cli_ver);
        fact(&format!("{label}: init session_ids"), init_ids);
        fact(
            &format!("{label}: answer, result session_id"),
            (turn.result.as_ref().map(|r| &r["result"]), session_of(turn)),
        );
        fact(
            &format!("{label}: costs (total, since_last, modelUsage)"),
            cost_summary(turn),
        );
        fact(&format!("{label}: files before -> after"), (before, after));
        fact(
            &format!("{label}: transcript lines (total, new, row_types)"),
            (delta.total_lines, delta.new_lines, &delta.row_types),
        );
        fact(
            &format!(
                "{label}: transcript chain (first_uuid, first_parent, matches_prev_last, last_uuid)"
            ),
            (
                &delta.first_new_uuid,
                &delta.first_new_parent,
                delta.parent_matches_prev_last,
                &delta.last_uuid,
            ),
        );
        fact(
            &format!("{label}: transcript entrypoints"),
            &delta.entrypoints,
        );
        fact(&format!("{label}: transcript name_rows"), &delta.name_rows);
    }
    assert!(
        t1.ended && t2.ended && t3.ended && t4.ended,
        "a turn did not end"
    );
}

/// `/model` may answer without a model; if it gives no `result`, a turn follows. Not `/cost`: on 2.1.339 it
/// answers with the account's usage and MCP servers, which are personal.
async fn capture_model_alias(alias: &str) {
    let test = format!("real_capture_model_alias_{alias}");
    let Some(run) = RealRun::start_with(&test, 1, alias) else {
        return;
    };
    let proj = record::project(&run);
    let mut p = Direct::spawn(&run, &proj, &chat_args("manual", alias));
    p.send("/model").await;
    let mut turn = p.turn(PROBE).await;
    let probed_locally = turn.ended;
    if !turn.ended {
        p.send("Reply with exactly the word OK and nothing else.")
            .await;
        turn = p.turn(TURN).await;
    }
    p.close().await;
    let saved = record::save(&run, 1, &format!("model_{alias}"));
    run.record();

    let text = saved.unwrap_or_else(|e| panic!("{e}"));
    let init = inits(&text);
    fact(
        &format!("{alias}: init model"),
        init.first().map(|i| &i["model"]),
    );
    fact(&format!("{alias}: /model answered locally"), probed_locally);
    fact(
        &format!("{alias}: result"),
        turn.result
            .as_ref()
            .map(|r| (&r["is_error"], &r["result"], &r["total_cost_usd"])),
    );
    assert!(turn.ended, "no result");
    assert_eq!(init.len(), 1);
}

#[tokio::test]
#[ignore = "real tier: spends quota, needs CLERSE_REAL=1"]
async fn real_capture_model_alias_haiku() {
    capture_model_alias("haiku").await;
}

#[tokio::test]
#[ignore = "real tier: spends quota, needs CLERSE_REAL=1"]
async fn real_capture_model_alias_sonnet() {
    capture_model_alias("sonnet").await;
}

#[tokio::test]
#[ignore = "real tier: spends quota, needs CLERSE_REAL=1"]
async fn real_capture_model_alias_opus() {
    capture_model_alias("opus").await;
}

#[tokio::test]
#[ignore = "real tier: spends quota, needs CLERSE_REAL=1"]
async fn real_capture_model_alias_fable() {
    capture_model_alias("fable").await;
}

#[tokio::test]
#[ignore = "real tier: spends quota, needs CLERSE_REAL=1"]
async fn real_capture_model_fable_turn() {
    let Some(run) = RealRun::start_with("real_capture_model_fable_turn", 1, "fable") else {
        return;
    };
    let proj = record::project(&run);
    let mut p = Direct::spawn(&run, &proj, &chat_args("manual", "fable"));
    p.send("Reply with exactly the word OK and nothing else.")
        .await;
    let turn = p.turn(TURN).await;
    p.close().await;
    let saved = record::save(&run, 1, "model_fable_turn");
    run.record();

    let text = saved.unwrap_or_else(|e| panic!("{e}"));
    let models: Vec<Value> = text
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| v["type"] == "assistant")
        .map(|v| v["message"]["model"].clone())
        .collect();
    fact("fable turn: assistant models", &models);
    fact(
        "fable turn: result",
        turn.result.as_ref().map(|r| {
            (
                &r["is_error"],
                &r["result"],
                &r["api_error_status"],
                &r["total_cost_usd"],
                &r["modelUsage"],
            )
        }),
    );
    assert!(turn.ended, "no result");
}

#[tokio::test]
#[ignore = "real tier: spends quota, needs CLERSE_REAL=1"]
async fn real_capture_task_tools() {
    let Some(run) = RealRun::start("real_capture_task_tools", 2) else {
        return;
    };
    let proj = record::project(&run);
    let (daemon, mut c) = run_daemon(&run).await;
    let (_, root) = c.new_chat(&proj).await;
    let reply = c
        .send(
            root,
            "Create one task with TaskCreate (subject: probe, description: a probe task), then \
             mark it in_progress with TaskUpdate. Use no other tool except ToolSearch to load \
             them. Then reply with exactly DONE.",
        )
        .await;
    let reply = c.ended(reply, TURN).await;
    let aside = match &reply {
        Some(node) if node.status == NodeStatus::Done => {
            let id = c
                .aside(
                    node.id,
                    "Mark task 1 completed with TaskUpdate (load it with ToolSearch first), then \
                     reply with exactly DONE.",
                )
                .await;
            c.aside_ended(id, TURN).await
        }
        _ => None,
    };
    daemon.shutdown().await;
    let saved = [
        record::save(&run, 1, "tasks_chat"),
        record::save(&run, 2, "tasks_btw"),
    ];
    run.record();

    let [chat, btw] = saved.map(|s| s.unwrap_or_else(|e| panic!("{e}")));
    let reply = reply.unwrap_or_else(|| panic!("the turn did not end within {TURN:?}"));
    let aside = aside.unwrap_or_else(|| panic!("the btw did not end"));
    for (name, text) in [("chat", &chat), ("btw", &btw)] {
        let asks: Vec<&str> = text
            .lines()
            .filter(|l| l.contains("\"can_use_tool\""))
            .collect();
        fact(&format!("{name}: can_use_tool requests"), asks.len());
    }
    fact(
        "chat tools",
        reply
            .content
            .tools
            .iter()
            .map(|t| &t.name)
            .collect::<Vec<_>>(),
    );
    fact(
        "btw tools",
        aside
            .content
            .tools
            .iter()
            .map(|t| (&t.name, &t.result))
            .collect::<Vec<_>>(),
    );
    assert_eq!(reply.status, NodeStatus::Done, "{reply:?}");
    assert_eq!(aside.status, NodeStatus::Done, "{aside:?}");
}
