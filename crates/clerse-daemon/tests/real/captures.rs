//! Records the CLI behaviour the daemon relies on (`dev/fixtures/claude/README.md`: what each one showed):
//! `CLERSE_REAL=1 cargo test -p clerse-daemon --test real <name> -- --ignored --nocapture`.
//! A capture prints the facts it was made for and asserts only what makes its fixture usable.

use crate::client::run_daemon;
use crate::record::{self, Direct, DirectTurn, chat_args};
use crate::run::RealRun;
use clerse_protocol::NodeStatus;
use serde_json::{Value, json};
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
    let base = std::env::var("CLAUDE_CONFIG_DIR")
        .ok()
        .filter(|s| !s.is_empty())
        .map_or_else(
            || Path::new(&std::env::var("HOME").unwrap_or_default()).join(".claude"),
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
    let Ok(text) = std::fs::read_to_string(&path) else {
        return TranscriptDelta::default();
    };
    let lines: Vec<&str> = text.lines().collect();
    let mut out = TranscriptDelta {
        total_lines: lines.len(),
        new_lines: lines.len().saturating_sub(prev_lines),
        ..Default::default()
    };
    for line in lines.iter().skip(prev_lines) {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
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
    let Some(run) = RealRun::start("real_capture_resume_in_place", 4) else {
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
    let s1 = session_of(&t1);
    let d1 = s1
        .as_deref()
        .map_or_default(|id| inspect_transcript_delta(&proj, id, 0, None));

    let files_before_2 = transcripts(&proj);
    let mut step2_args = base_args.clone();
    if let Some(id) = &s1 {
        step2_args.extend([
            "--resume".into(),
            id.clone(),
            "--name".into(),
            "br-First name".into(),
        ]);
    }
    let mut p2 = Direct::spawn(&run, &proj, &step2_args);
    p2.send("Also remember the code word BANANA. Reply with exactly OK.")
        .await;
    let t2 = p2.turn(TURN).await;
    p2.close().await;
    let files_after_2 = transcripts(&proj);
    let d2 = s1.as_deref().map_or_default(|id| {
        inspect_transcript_delta(&proj, id, d1.total_lines, d1.last_uuid.as_deref())
    });

    let files_before_3 = transcripts(&proj);
    let step3_args = s1.as_deref().map_or_else(
        || base_args.clone(),
        |id| plain_resume_args(run.model(), id),
    );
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
    let d3 = s1
        .as_deref()
        .map_or_default(|id| inspect_transcript_delta(&proj, id, d2.total_lines, prev_uuid_3));

    let files_before_4 = transcripts(&proj);
    let mut step4_args = base_args;
    if let Some(id) = &s1 {
        step4_args.extend(["--resume".into(), id.clone()]);
    }
    let mut p4 = Direct::spawn(&run, &proj, &step4_args);
    p4.send("What three code words did I ask you to remember? Reply with just the three words.")
        .await;
    let t4 = p4.turn(TURN).await;
    p4.close().await;
    let files_after_4 = transcripts(&proj);
    let prev_uuid_4 = d3.last_uuid.as_deref().or(prev_uuid_3);
    let d4 = s1
        .as_deref()
        .map_or_default(|id| inspect_transcript_delta(&proj, id, d3.total_lines, prev_uuid_4));

    let saved = [
        record::save(&run, 1, "resume_in_place_1"),
        record::save(&run, 2, "resume_in_place_2"),
        record::save(&run, 3, "resume_in_place_3"),
        record::save(&run, 4, "resume_in_place_4"),
    ];
    run.record();

    let [f1, f2, f3, f4] = saved.map(|s| s.unwrap_or_else(|e| panic!("{e}")));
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

const SOME_WORDS: usize = 300;
const STOP_MARK: &str = "[Request interrupted";

struct Row {
    kind: String,
    uuid: Option<String>,
    parent: Option<String>,
    entrypoint: Option<String>,
    marks: Vec<&'static str>,
    text: String,
}

impl Row {
    fn read(line: &str) -> Row {
        let v: Value = serde_json::from_str(line).unwrap_or_default();
        let id = |key: &str| v[key].as_str().map(str::to_owned);
        let content = &v["message"]["content"];
        let blocks = content.as_array().into_iter().flatten();
        let text: String = (blocks.filter_map(|b| b["text"].as_str()))
            .chain(content.as_str())
            .collect();
        let flags = ["isMeta", "isCompactSummary", "isApiErrorMessage"];
        let mut marks: Vec<_> = flags.into_iter().filter(|key| v[key] == true).collect();
        let set = ["forkedFrom", "logicalParentUuid", "compactMetadata"];
        marks.extend(set.into_iter().filter(|key| !v[key].is_null()));
        marks.extend((v["message"]["model"] == "<synthetic>").then_some("synthetic"));
        marks.extend(text.starts_with(STOP_MARK).then_some("stop"));
        Row {
            kind: [&v["type"], &v["subtype"]]
                .map(|word| word.as_str().unwrap_or("-"))
                .join(":"),
            uuid: id("uuid"),
            parent: id("parentUuid"),
            entrypoint: id("entrypoint"),
            marks,
            text,
        }
    }

    fn said_by(&self, who: &str) -> Option<&str> {
        (self.kind.split(':').next() == Some(who)).then_some(self.text.as_str())
    }

    fn told(&self) -> String {
        let id = |id: &Option<String>| id.clone().unwrap_or_else(|| "-".into());
        format!(
            "{} uuid={} parent={} entrypoint={} marks={:?} text={}B",
            self.kind,
            id(&self.uuid),
            id(&self.parent),
            id(&self.entrypoint),
            self.marks,
            self.text.len()
        )
    }
}

fn rows(proj: &Path, session: &str) -> Vec<Row> {
    let path = transcripts_dir(proj).join(format!("{session}.jsonl"));
    let text = std::fs::read_to_string(path).unwrap_or_default();
    text.lines().map(Row::read).collect()
}

fn processes(run: &RealRun) -> u32 {
    let started = |n: &u32| run.dir().join(format!("claude-{n}.ndjson")).exists();
    (1..).take_while(started).count() as u32
}

async fn none_works_in(proj: &Path) {
    let works = || {
        let all = std::fs::read_dir("/proc").expect("the list of processes");
        all.flatten()
            .any(|p| std::fs::read_link(p.path().join("cwd")).is_ok_and(|cwd| cwd == proj))
    };
    let mut look = tokio::time::interval(Duration::from_millis(20));
    let all_ended = async {
        while works() {
            look.tick().await;
        }
    };
    (tokio::time::timeout(PROBE, all_ended).await).expect("the step's processes end");
}

struct Left {
    process: u32,
    out: String,
    session: String,
    delta: TranscriptDelta,
    new: Vec<Row>,
}

impl Left {
    fn streamed(&self) -> String {
        self.out.lines().filter_map(record::words).collect()
    }

    fn holds(&self, who: &str, text: &str) -> bool {
        (self.new.iter()).any(|row| row.said_by(who).is_some_and(|said| said.contains(text)))
    }

    fn kept_of_the_stopped_reply(&self, step: &str, question: &str) -> String {
        let kept: String = (self.new.iter())
            .filter_map(|row| row.said_by("assistant"))
            .collect();
        let streamed = self.streamed();
        fact(
            &format!("{step}: the question is in the file"),
            self.holds("user", question),
        );
        fact(
            &format!("{step}: bytes streamed, bytes in the file, the file's begin the streamed"),
            (streamed.len(), kept.len(), streamed.starts_with(&kept)),
        );
        fact(
            &format!("{step}: a row marks the stop"),
            self.new.iter().any(|row| row.marks.contains(&"stop")),
        );
        kept
    }
}

async fn left_by(run: &RealRun, proj: &Path, step: &str, before: Option<&Left>) -> Left {
    none_works_in(proj).await;
    let process = processes(run);
    let path = run.dir().join(format!("claude-{process}.ndjson"));
    let out = std::fs::read_to_string(path).expect("the step's stdout");
    let init = inits(&out).pop().unwrap_or_default();
    let session = init["session_id"].as_str().unwrap_or_default().to_owned();
    let before = before.filter(|b| b.session == session).map(|b| &b.delta);
    let lines = before.map_or(0, |b| b.total_lines);
    let last = before.and_then(|b| b.last_uuid.as_deref());
    let delta = inspect_transcript_delta(proj, &session, lines, last);
    let new: Vec<Row> = rows(proj, &session).into_iter().skip(lines).collect();
    fact(&format!("{step}: CLI"), &init["claude_code_version"]);
    fact(&format!("{step}: processes so far"), process);
    fact(&format!("{step}: session in init"), &session);
    fact(
        &format!("{step}: it went on in the session before"),
        before.is_some(),
    );
    fact(&format!("{step}: files after"), transcripts(proj));
    fact(
        &format!("{step}: first new parentUuid is the last uuid before"),
        delta.parent_matches_prev_last,
    );
    fact(&format!("{step}: entrypoints"), &delta.entrypoints);
    for row in &new {
        fact(&format!("{step}: row"), row.told());
    }
    Left {
        process,
        out,
        session,
        delta,
        new,
    }
}

fn answer(turn: &DirectTurn) -> Value {
    let result = turn.result.as_ref();
    result.map_or(Value::Null, |r| {
        json!([r["result"], r["errors"], r["is_error"]])
    })
}

#[tokio::test]
#[ignore = "real tier: spends quota, needs CLERSE_REAL=1"]
async fn real_capture_resume_after_a_stop() {
    const NUMBERS: &str = "Write the numbers from 1 to 300 in words, one per line. Use no tool.";
    const MONTHS: &str = "Write every month from January 1990 to December 2015, one per line, \
                          like: January 1990. Use no tool.";
    let Some(run) = RealRun::start("real_capture_resume_after_a_stop", 10) else {
        return;
    };
    let proj = record::project(&run);
    let (daemon, mut c) = run_daemon(&run).await;
    let keep_none = json!({"scope": "global", "key": "live_memory_mb", "value": 0});
    c.call("settings.set", keep_none).await;
    let (_, root) = c.new_chat(&proj).await;

    let first = c
        .send(
            root,
            "Remember the code word PINEAPPLE. Reply with exactly OK.",
        )
        .await;
    let first = c.ended(first, TURN).await.expect("step 1 ends");
    let one = left_by(&run, &proj, "step 1", None).await;

    let stopped = c.send(first.id, NUMBERS).await;
    assert!(c.wrote(stopped, SOME_WORDS, TURN).await, "step 2 writes");
    c.call("turn.cancel", json!({"node_id": stopped})).await;
    let stopped = c.ended(stopped, TURN).await.expect("step 2 ends");
    let two = left_by(&run, &proj, "step 2", Some(&one)).await;
    let kept = two.kept_of_the_stopped_reply("step 2", NUMBERS);
    let ours = &stopped.content.text;
    fact(
        "step 2: bytes in our database, they begin with the file's",
        (ours.len(), ours.starts_with(&kept)),
    );
    fact(
        "step 2: status, end",
        (&stopped.status, &stopped.content.end),
    );

    let branch = c
        .send(first.id, "Reply with exactly the word BRANCH.")
        .await;
    let branch = c.ended(branch, TURN).await.expect("step 3 ends");
    let three = left_by(&run, &proj, "step 3", None).await;
    daemon.shutdown().await;
    let copied = |row: &&Row| row.uuid.is_some() && one.new.iter().any(|o| o.uuid == row.uuid);
    let copied: Vec<&Row> = three.new.iter().filter(copied).collect();
    fact(
        "step 3: rows with a uuid in step 1, of them in the copy, their entrypoints",
        (
            one.new.iter().filter(|row| row.uuid.is_some()).count(),
            copied.len(),
            (copied.iter().map(|row| &row.entrypoint)).collect::<BTreeSet<_>>(),
        ),
    );

    let resume = plain_resume_args(run.model(), &two.session);
    let mut p = Direct::spawn(&run, &proj, &resume);
    p.send(
        "What code word did I ask you to remember, and what is the last number you wrote? \
         Reply with just the two.",
    )
    .await;
    let t4 = p.turn(TURN).await;
    p.close().await;
    let four = left_by(&run, &proj, "step 4", Some(&two)).await;
    fact("step 4: answer", answer(&t4));
    fact("step 4: last line streamed", two.streamed().lines().last());

    let mut partial = resume.clone();
    partial.push("--include-partial-messages".into());
    let mut p = Direct::spawn(&run, &proj, &partial);
    p.send(MONTHS).await;
    assert!(p.wrote(SOME_WORDS, TURN).await, "step 5 writes");
    p.kill().await;
    let five = left_by(&run, &proj, "step 5", Some(&four)).await;
    five.kept_of_the_stopped_reply("step 5", MONTHS);

    let mut p = Direct::spawn(&run, &proj, &resume);
    p.send(
        "What code word did I ask you to remember, and what did I ask you to do right before \
         this message? Reply in one line.",
    )
    .await;
    let t6 = p.turn(TURN).await;
    p.close().await;
    let six = left_by(&run, &proj, "step 6", Some(&five)).await;
    fact("step 6: answer", answer(&t6));

    let saved = [
        record::save(&run, four.process, "resume_after_stop"),
        record::save(&run, six.process, "resume_after_kill"),
    ];
    run.record();
    for text in saved {
        text.unwrap_or_else(|e| panic!("{e}"));
    }
    assert_eq!(first.status, NodeStatus::Done, "{first:?}");
    assert_eq!(branch.status, NodeStatus::Done, "{branch:?}");
    assert!(t4.ended && t6.ended, "a turn did not end");
}

fn lines_of_turn(out: &str, turns_before: usize) -> Vec<Value> {
    let lines = out.lines().filter_map(|l| serde_json::from_str(l).ok());
    let mut over = 0;
    lines
        .filter(|v: &Value| {
            let here = over == turns_before;
            over += usize::from(v["type"] == "result");
            here
        })
        .collect()
}

#[tokio::test]
#[ignore = "real tier: spends quota, needs CLERSE_REAL=1"]
async fn real_capture_compact() {
    const MOST_IDS: usize = 16;
    const ASK: &str = "Which code words did I ask you to remember? Reply with just the words.";
    let Some(run) = RealRun::start("real_capture_compact", 2 + MOST_IDS as u32) else {
        return;
    };
    let proj = record::project(&run);
    let args = chat_args("auto", run.model());
    let earlier = [
        "Remember the code word PINEAPPLE. Reply with exactly OK.",
        "Tell me about the river Nile in five sentences. Use no tool.",
        "Tell me about the river Rhine in five sentences. Use no tool.",
        "Tell me about the river Amazon in five sentences. Use no tool.",
    ];
    let mut chat = Direct::spawn(&run, &proj, &args);
    let mut ended = true;
    let mut session = String::new();
    for prompt in earlier {
        chat.send(prompt).await;
        let turn = chat.turn(TURN).await;
        ended &= turn.ended;
        session = session_of(&turn).unwrap_or_default();
    }
    let before = rows(&proj, &session).len();
    chat.send("/compact").await;
    let compacted = chat.turn(TURN).await;
    let after = rows(&proj, &session).len();
    chat.send("Also remember the code word WALNUT. Reply with exactly OK.")
        .await;
    let walnut = chat.turn(TURN).await;
    chat.send(ASK).await;
    let both = chat.turn(TURN).await;
    chat.close().await;
    ended &= compacted.ended && walnut.ended && both.ended;
    let whole = left_by(&run, &proj, "the chat", None).await;
    fact("/compact: result", answer(&compacted));
    fact("the same process, two messages later", answer(&both));
    fact(
        "sessions: before, /compact, after",
        (&session, session_of(&compacted), session_of(&both)),
    );
    fact("rows before /compact, after its result", (before, after));

    let mut ids: Vec<(String, String)> = Vec::new();
    let of_compact = (whole.new.iter().skip(before))
        .take_while(|row| !row.said_by("user").is_some_and(|t| t.contains("WALNUT")));
    for row in of_compact {
        if let Some(uuid) = &row.uuid {
            ids.push((format!("row {} {:?}", row.kind, row.marks), uuid.clone()));
        }
    }
    for turn in [earlier.len(), earlier.len() + 1] {
        for v in lines_of_turn(&whole.out, turn) {
            let kind = [&v["type"], &v["subtype"], &v["event"]["type"]]
                .map(|word| word.as_str().unwrap_or("-"))
                .join(":");
            let uuid = v["uuid"].as_str();
            fact(&format!("stdout of turn {}", turn + 1), (&kind, uuid));
            let is_whole = turn == earlier.len() && v["type"] != "stream_event";
            if let Some(uuid) = uuid.filter(|_| is_whole) {
                ids.push((format!("stdout {kind}"), uuid.to_owned()));
            }
        }
    }
    let mut tried = BTreeSet::new();
    for (what, uuid) in &ids {
        if !tried.insert(uuid) || tried.len() > MOST_IDS {
            fact("not tried (again)", (what, uuid));
            continue;
        }
        let mut cut = args.clone();
        cut.extend(["--resume", &session, "--fork-session"].map(str::to_owned));
        cut.extend(["--resume-session-at", uuid].map(str::to_owned));
        let mut copy = Direct::spawn(&run, &proj, &cut);
        copy.send(ASK).await;
        let turn = copy.turn(TURN).await;
        copy.close().await;
        let copy = left_by(&run, &proj, "copy", None).await;
        fact("cut at", (what, uuid));
        fact("cut: answer", answer(&turn));
        fact(
            "cut: the copy holds the summary, WALNUT",
            (
                (copy.new.iter()).any(|row| row.marks.contains(&"isCompactSummary")),
                copy.holds("user", "WALNUT"),
            ),
        );
    }

    let mut p = Direct::spawn(&run, &proj, &plain_resume_args(run.model(), &session));
    p.send(ASK).await;
    let resumed = p.turn(TURN).await;
    p.close().await;
    left_by(&run, &proj, "resumed", Some(&whole)).await;
    fact("resumed: answer", answer(&resumed));

    let saved = record::save(&run, whole.process, "compact");
    run.record();
    saved.unwrap_or_else(|e| panic!("{e}"));
    assert!(ended && resumed.ended, "a turn did not end");
    assert!(
        whole
            .new
            .iter()
            .any(|r| r.kind == "system:compact_boundary"),
        "nothing was compacted"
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
