//! Records the CLI behaviour the daemon relies on (`dev/fixtures/claude/README.md`: what each one showed):
//! `CLERSE_REAL=1 cargo test -p clerse-daemon --test real <name> -- --ignored --nocapture`.
//! A capture prints the facts it was made for and asserts only what makes its fixture usable.

use crate::client::run_daemon;
use crate::record::{self, Direct, DirectTurn, chat_args};
use crate::run::{DEFAULT_MODEL, RealRun};
use clerse_protocol::NodeStatus;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;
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

fn project_transcripts_dir(config_dir: &Path, proj: &Path) -> PathBuf {
    let key: String = proj
        .to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    config_dir.join("projects").join(key)
}

fn claude_config_dir() -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|s| !s.is_empty())
        .map_or_else(
            || {
                PathBuf::from(std::env::var_os("HOME").expect("find Claude's config directory"))
                    .join(".claude")
            },
            PathBuf::from,
        )
}

fn transcripts_in(config_dir: &Path, proj: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(project_transcripts_dir(config_dir, proj))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn transcripts(proj: &Path) -> Vec<String> {
    transcripts_in(&claude_config_dir(), proj)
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
    config_dir: &Path,
    proj: &Path,
    session_id: &str,
    prev_lines: usize,
    prev_last_uuid: Option<&str>,
) -> TranscriptDelta {
    let path = project_transcripts_dir(config_dir, proj).join(format!("{session_id}.jsonl"));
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

struct ResumeStepReport {
    label: &'static str,
    raw: String,
    turn: DirectTurn,
    files_before: Vec<String>,
    files_after: Vec<String>,
    delta: TranscriptDelta,
}

fn spawn_direct(run: &RealRun, proj: &Path, args: &[String], config_dir: Option<&Path>) -> Direct {
    match config_dir {
        Some(folder) => Direct::spawn_in(run, proj, args, folder),
        None => Direct::spawn(run, proj, args),
    }
}

async fn run_resume_in_place(
    run: RealRun,
    config_dir: Option<&Path>,
    wait: Duration,
) -> [ResumeStepReport; 4] {
    let transcripts_base = config_dir.map_or_else(claude_config_dir, Path::to_path_buf);
    let proj = record::project(&run);
    let base_args = chat_args("auto", run.model());

    let files_before_1 = transcripts_in(&transcripts_base, &proj);
    let mut step1_args = base_args.clone();
    step1_args.extend(["--name".into(), "First name".into()]);
    let mut p1 = spawn_direct(&run, &proj, &step1_args, config_dir);
    p1.send("Remember the code word PINEAPPLE. Reply with exactly OK.")
        .await;
    let t1 = p1.turn(wait).await;
    p1.close().await;
    let files_after_1 = transcripts_in(&transcripts_base, &proj);
    let id = session_of(&t1).expect("first turn must report a session id to resume");
    assert!(
        !id.is_empty() && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'),
        "first turn reported an invalid session id"
    );
    let d1 = inspect_transcript_delta(&transcripts_base, &proj, &id, 0, None);

    let files_before_2 = transcripts_in(&transcripts_base, &proj);
    let mut step2_args = base_args.clone();
    step2_args.extend([
        "--resume".into(),
        id.clone(),
        "--name".into(),
        "br-First name".into(),
    ]);
    let mut p2 = spawn_direct(&run, &proj, &step2_args, config_dir);
    p2.send("Also remember the code word BANANA. Reply with exactly OK.")
        .await;
    let t2 = p2.turn(wait).await;
    p2.close().await;
    let files_after_2 = transcripts_in(&transcripts_base, &proj);
    let d2 = inspect_transcript_delta(
        &transcripts_base,
        &proj,
        &id,
        d1.total_lines,
        d1.last_uuid.as_deref(),
    );

    let files_before_3 = transcripts_in(&transcripts_base, &proj);
    let step3_args = plain_resume_args(run.model(), &id);
    let mut p3 = spawn_direct(&run, &proj, &step3_args, config_dir);
    p3.send(
        "What two code words did I ask you to remember? Also remember the code word CHERRY. \
         Reply with just the two words and OK.",
    )
    .await;
    let t3 = p3.turn(wait).await;
    p3.close().await;
    let files_after_3 = transcripts_in(&transcripts_base, &proj);
    let prev_uuid_3 = d2.last_uuid.as_deref().or(d1.last_uuid.as_deref());
    let d3 = inspect_transcript_delta(&transcripts_base, &proj, &id, d2.total_lines, prev_uuid_3);

    let files_before_4 = transcripts_in(&transcripts_base, &proj);
    let mut step4_args = base_args;
    step4_args.extend(["--resume".into(), id.clone()]);
    let mut p4 = spawn_direct(&run, &proj, &step4_args, config_dir);
    p4.send("What three code words did I ask you to remember? Reply with just the three words.")
        .await;
    let t4 = p4.turn(wait).await;
    p4.close().await;
    let files_after_4 = transcripts_in(&transcripts_base, &proj);
    let prev_uuid_4 = d3.last_uuid.as_deref().or(prev_uuid_3);
    let d4 = inspect_transcript_delta(&transcripts_base, &proj, &id, d3.total_lines, prev_uuid_4);

    let [f1, f2, f3, f4] = [1, 2, 3, 4].map(|step| {
        std::fs::read_to_string(run.dir().join(format!("claude-{step}.ndjson")))
            .unwrap_or_else(|e| panic!("cannot read step {step} output: {e}"))
    });
    run.record();

    [
        ResumeStepReport {
            label: "step1",
            raw: f1,
            turn: t1,
            files_before: files_before_1,
            files_after: files_after_1,
            delta: d1,
        },
        ResumeStepReport {
            label: "step2",
            raw: f2,
            turn: t2,
            files_before: files_before_2,
            files_after: files_after_2,
            delta: d2,
        },
        ResumeStepReport {
            label: "step3",
            raw: f3,
            turn: t3,
            files_before: files_before_3,
            files_after: files_after_3,
            delta: d3,
        },
        ResumeStepReport {
            label: "step4",
            raw: f4,
            turn: t4,
            files_before: files_before_4,
            files_after: files_after_4,
            delta: d4,
        },
    ]
}

#[tokio::test]
#[ignore = "real tier: spends quota, needs CLERSE_REAL=1"]
async fn real_capture_resume_in_place() {
    let Some(run) = RealRun::start_with("real_capture_resume_in_place", 4, DEFAULT_MODEL) else {
        return;
    };
    let steps = run_resume_in_place(run, None, TURN).await;
    for step in &steps {
        let init_ids: Vec<Value> = inits(&step.raw)
            .into_iter()
            .map(|i| i["session_id"].clone())
            .collect();
        let cli_ver = inits(&step.raw)
            .first()
            .map(|i| i["claude_code_version"].clone());
        fact(&format!("{}: cli_version", step.label), cli_ver);
        fact(&format!("{}: init session_ids", step.label), init_ids);
        fact(
            &format!("{}: answer, result session_id", step.label),
            (
                step.turn.result.as_ref().map(|r| &r["result"]),
                session_of(&step.turn),
            ),
        );
        fact(
            &format!("{}: costs (total, since_last, modelUsage)", step.label),
            cost_summary(&step.turn),
        );
        fact(
            &format!("{}: files before -> after", step.label),
            (&step.files_before, &step.files_after),
        );
        fact(
            &format!("{}: transcript lines (total, new, row_types)", step.label),
            (
                step.delta.total_lines,
                step.delta.new_lines,
                &step.delta.row_types,
            ),
        );
        fact(
            &format!(
                "{}: transcript chain (first_uuid, first_parent, matches_prev_last, last_uuid)",
                step.label
            ),
            (
                &step.delta.first_new_uuid,
                &step.delta.first_new_parent,
                step.delta.parent_matches_prev_last,
                &step.delta.last_uuid,
            ),
        );
        fact(
            &format!("{}: transcript entrypoints", step.label),
            &step.delta.entrypoints,
        );
        fact(
            &format!("{}: transcript name_rows", step.label),
            &step.delta.name_rows,
        );
    }
    assert!(steps.iter().all(|s| s.turn.ended), "a turn did not end");
}

#[tokio::test]
async fn resume_in_place_probe_runs_four_steps_and_inspects_transcripts() {
    let scratch = tempfile::tempdir().unwrap();
    let at = |name: &str| scratch.path().join(name);
    let config = at("config");
    std::fs::create_dir(&config).unwrap();
    std::fs::write(at("ledger.csv"), "date,test,model,total_cost_usd\n").unwrap();
    let script = format!(
        r#"#!/bin/sh
set -eu
log='{}'
state='{}'
printf '%s\n' "$*" >>"$log"
step=1
if [ -f "$state" ]; then
  step=$(cat "$state")
  step=$((step + 1))
fi
printf '%s\n' "$step" >"$state"
IFS= read -r _ || true
key=$(pwd | LC_ALL=C tr -c 'A-Za-z0-9\n' '-')
tdir="$CLAUDE_CONFIG_DIR/projects/$key"
mkdir -p "$tdir"
tfile="$tdir/sess-1.jsonl"
case "$step" in
  1)
    printf '%s\n' \
      '{{"type":"session-owner","accountId":"acct-secret","uuid":"owner-1","entrypoint":"secret-ep","customTitle":"hidden"}}' \
      '{{"type":"custom-title","customTitle":"First name"}}' \
      '{{"type":"agent-name","agentName":"First name"}}' \
      '{{"type":"user","uuid":"u1","parentUuid":null,"entrypoint":"sdk-cli"}}' \
      '{{"type":"assistant","uuid":"a1","parentUuid":"u1","entrypoint":"sdk-cli"}}' >>"$tfile"
    total=0.004; turn=0.004; reply='OK'
    ;;
  2)
    printf '%s\n' \
      '{{"type":"custom-title","customTitle":"br-First name"}}' \
      '{{"type":"agent-name","agentName":"br-First name"}}' \
      '{{"type":"user","uuid":"u2","parentUuid":"a1","entrypoint":"sdk-cli"}}' \
      '{{"type":"assistant","uuid":"a2","parentUuid":"u2","entrypoint":"sdk-cli"}}' >>"$tfile"
    total=0.005; turn=0.001; reply='OK'
    ;;
  3)
    printf '%s\n' \
      '{{"type":"user","uuid":"u3","parentUuid":"a2","entrypoint":"sdk-cli"}}' \
      '{{"type":"assistant","uuid":"a3","parentUuid":"u3","entrypoint":"sdk-cli"}}' >>"$tfile"
    total=0.007; turn=0.002; reply='PINEAPPLE BANANA OK'
    ;;
  4)
    printf '%s\n' \
      '{{"type":"user","uuid":"u4","parentUuid":"a3","entrypoint":"sdk-cli"}}' \
      '{{"type":"assistant","uuid":"a4","parentUuid":"u4","entrypoint":"sdk-cli"}}' >>"$tfile"
    total=0.008; turn=0.001; reply='PINEAPPLE BANANA CHERRY'
    ;;
esac
printf '{{"type":"system","subtype":"init","session_id":"sess-1","claude_code_version":"2.1.358"}}\n'
printf '{{"type":"result","subtype":"success","session_id":"sess-1","result":"%s","total_cost_usd":%s,"model_usage_since_last_result":{{"claude-haiku-5-5":{{"costUSD":%s}}}},"modelUsage":{{"claude-haiku-5-5":{{"costUSD":%s}}}}}}\n' "$reply" "$total" "$turn" "$total"
"#,
        at("argv.log").display(),
        at("step").display(),
    );
    std::fs::write(at("claude"), script).unwrap();
    std::fs::set_permissions(at("claude"), std::fs::Permissions::from_mode(0o755)).unwrap();

    let run = RealRun::open(
        "resume_in_place_probe",
        4,
        DEFAULT_MODEL,
        &at("ledger.csv"),
        &at("claude"),
    )
    .unwrap();
    let steps = run_resume_in_place(run, Some(&config), Duration::from_secs(10)).await;

    assert!(steps.iter().all(|s| s.turn.ended));
    for step in &steps {
        let init_lines = inits(&step.raw);
        let ids: Vec<&str> = init_lines
            .iter()
            .filter_map(|i| i["session_id"].as_str())
            .collect();
        assert_eq!(ids, ["sess-1"], "{}", step.label);
        assert_eq!(session_of(&step.turn).as_deref(), Some("sess-1"));
        assert_eq!(
            step.delta.entrypoints,
            BTreeSet::from(["sdk-cli".to_owned()])
        );
    }

    assert!(steps[0].files_before.is_empty());
    assert_eq!(steps[0].files_after, ["sess-1.jsonl"]);
    for step in &steps[1..] {
        assert_eq!(step.files_before, ["sess-1.jsonl"]);
        assert_eq!(step.files_after, ["sess-1.jsonl"]);
    }

    assert_eq!(
        steps[0].delta.row_types,
        [
            "session-owner",
            "custom-title",
            "agent-name",
            "user",
            "assistant"
        ]
    );
    assert_eq!(steps[0].delta.first_new_uuid.as_deref(), Some("u1"));
    assert_eq!(steps[0].delta.first_new_parent, None);
    assert!(!steps[0].delta.parent_matches_prev_last);
    assert_eq!(steps[0].delta.last_uuid.as_deref(), Some("a1"));
    assert_eq!(
        steps[0].delta.name_rows,
        [
            (
                "custom-title".into(),
                vec!["customTitle".into()],
                Some("First name".into())
            ),
            (
                "agent-name".into(),
                vec!["agentName".into()],
                Some("First name".into())
            ),
        ]
    );

    assert!(steps[1].delta.parent_matches_prev_last);
    assert_eq!(steps[1].delta.first_new_parent.as_deref(), Some("a1"));
    assert_eq!(steps[1].delta.last_uuid.as_deref(), Some("a2"));
    assert_eq!(
        steps[1].delta.name_rows,
        [
            (
                "custom-title".into(),
                vec!["customTitle".into()],
                Some("br-First name".into())
            ),
            (
                "agent-name".into(),
                vec!["agentName".into()],
                Some("br-First name".into())
            ),
        ]
    );

    assert!(steps[2].delta.parent_matches_prev_last);
    assert_eq!(steps[2].delta.first_new_parent.as_deref(), Some("a2"));
    assert_eq!(steps[2].delta.last_uuid.as_deref(), Some("a3"));
    assert!(steps[2].delta.name_rows.is_empty());

    assert!(steps[3].delta.parent_matches_prev_last);
    assert_eq!(steps[3].delta.first_new_parent.as_deref(), Some("a3"));
    assert_eq!(steps[3].delta.last_uuid.as_deref(), Some("a4"));
    assert!(steps[3].delta.name_rows.is_empty());

    assert_eq!(
        cost_summary(&steps[1].turn),
        Some((
            json!(0.005),
            json!({"claude-haiku-5-5": 0.001}),
            json!({"claude-haiku-5-5": 0.005}),
        ))
    );

    let argv_log = std::fs::read_to_string(at("argv.log")).unwrap();
    let argv: Vec<&str> = argv_log.lines().collect();
    assert_eq!(argv.len(), 4);
    for line in &argv {
        assert!(!line.contains("--fork-session"), "{line}");
        assert!(!line.contains("--resume-session-at"), "{line}");
    }
    assert!(argv[0].contains("--name First name") && !argv[0].contains("--resume"));
    assert!(argv[1].contains("--resume sess-1") && argv[1].contains("--name br-First name"));
    assert!(
        argv[2].contains("--resume sess-1")
            && argv[2].contains("--verbose")
            && !argv[2].contains("--permission-mode")
            && !argv[2].contains("--tools")
            && !argv[2].contains("--name")
    );
    assert!(
        argv[3].contains("--resume sess-1")
            && argv[3].contains("--permission-mode auto")
            && !argv[3].contains("--name")
    );

    let ledger = std::fs::read_to_string(at("ledger.csv")).unwrap();
    assert!(ledger.ends_with(",resume_in_place_probe,haiku,0.024000\n"));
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
