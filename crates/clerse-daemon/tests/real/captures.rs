//! Records the CLI behaviour the daemon relies on (`dev/fixtures/claude/README.md`: what each one showed):
//! `CLERSE_REAL=1 cargo test -p clerse-daemon --test real <name> -- --ignored --nocapture`.
//! A capture prints the facts it was made for and asserts only what makes its fixture usable.

use crate::client::{AllowedCall, Client, run_daemon, run_daemon_with_agent_tools};
use crate::record::{self, Direct, DirectTurn, chat_args};
use crate::run::RealRun;
use clerse_protocol::{Event, Node, NodeStatus, Role, Writer, WrittenBy};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs::{File, Permissions};
use std::hash::{BuildHasher, RandomState};
use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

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
    let text = session_text(proj, session_id);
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

struct Ended {
    session: String,
    result: Value,
    asked: Vec<String>,
}

async fn say(p: &mut Direct, words: &str, wait: Duration) -> Ended {
    p.send(words).await;
    let DirectTurn {
        ended,
        asked,
        result,
    } = p.turn(wait).await;
    let result = result.filter(|_| ended);
    let result = result.unwrap_or_else(|| panic!("the turn did not end: {words}"));
    let session = result["session_id"].as_str();
    let session = session.unwrap_or_else(|| panic!("no session id after: {words}"));
    Ended {
        session: session.to_owned(),
        result,
        asked,
    }
}

fn cost_summary(turn: &Ended) -> (Value, Value, Value) {
    let r = &turn.result;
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
    (r["total_cost_usd"].clone(), since, usage)
}

fn session_text(proj: &Path, session: &str) -> String {
    let path = transcripts_dir(proj).join(format!("{session}.jsonl"));
    std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("cannot read the session file {session}: {e}"))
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
    let t1 = say(
        &mut first,
        "Remember the code word PINEAPPLE. Reply with exactly OK.",
        TURN,
    )
    .await;
    let before = transcripts(&proj);
    let cleared = say(&mut first, "/clear", PROBE).await;
    let after = transcripts(&proj);
    let t3 = say(&mut first, question, TURN).await;
    first.close().await;

    let mut resumed_args = args.clone();
    resumed_args.extend(["--resume", &t1.session, "--fork-session"].map(str::to_owned));
    let mut fork = Direct::spawn(&run, &proj, &resumed_args);
    let t4 = say(&mut fork, question, TURN).await;
    fork.close().await;

    let mut fresh = Direct::spawn(&run, &proj, &args);
    let t5 = say(&mut fresh, question, TURN).await;
    fresh.close().await;

    let saved = [
        record::save(&run, 1, "session_clear"),
        record::save(&run, 2, "session_resumed"),
        record::save(&run, 3, "session_fresh"),
    ];
    run.record();

    let [clear, resumed, fresh_text] = saved.map(|s| s.unwrap_or_else(|e| panic!("{e}")));
    fact("first session", &t1.session);
    fact(
        "/clear: result line",
        (&cleared.result["subtype"], &cleared.result["result"]),
    );
    fact("/clear: control requests", &cleared.asked);
    fact("transcripts before /clear", &before);
    fact("transcripts after /clear", &after);
    fact(
        "after /clear: answer, session",
        (&t3.result["result"], &t3.session),
    );
    fact(
        "resumed: answer, session",
        (&t4.result["result"], &t4.session),
    );
    fact(
        "fresh: answer, session",
        (&t5.result["result"], &t5.session),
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
    let t1 = say(
        &mut p1,
        "Remember the code word PINEAPPLE. Reply with exactly OK.",
        TURN,
    )
    .await;
    p1.close().await;
    let files_after_1 = transcripts(&proj);
    let id = t1.session.as_str();
    let d1 = inspect_transcript_delta(&proj, id, 0, None);

    let files_before_2 = transcripts(&proj);
    let mut step2_args = base_args.clone();
    step2_args.extend(["--resume", id, "--name", "br-First name"].map(str::to_owned));
    let mut p2 = Direct::spawn(&run, &proj, &step2_args);
    let t2 = say(
        &mut p2,
        "Also remember the code word BANANA. Reply with exactly OK.",
        TURN,
    )
    .await;
    p2.close().await;
    let files_after_2 = transcripts(&proj);
    let d2 = inspect_transcript_delta(&proj, id, d1.total_lines, d1.last_uuid.as_deref());

    let files_before_3 = transcripts(&proj);
    let step3_args = plain_resume_args(run.model(), id);
    let mut p3 = Direct::spawn(&run, &proj, &step3_args);
    let t3 = say(
        &mut p3,
        "What two code words did I ask you to remember? Also remember the code word CHERRY. \
         Reply with just the two words and OK.",
        TURN,
    )
    .await;
    p3.close().await;
    let files_after_3 = transcripts(&proj);
    let prev_uuid_3 = d2.last_uuid.as_deref().or(d1.last_uuid.as_deref());
    let d3 = inspect_transcript_delta(&proj, id, d2.total_lines, prev_uuid_3);

    let files_before_4 = transcripts(&proj);
    let mut step4_args = base_args;
    step4_args.extend(["--resume", id].map(str::to_owned));
    let mut p4 = Direct::spawn(&run, &proj, &step4_args);
    let t4 = say(
        &mut p4,
        "What three code words did I ask you to remember? Reply with just the three words.",
        TURN,
    )
    .await;
    p4.close().await;
    let files_after_4 = transcripts(&proj);
    let prev_uuid_4 = d3.last_uuid.as_deref().or(prev_uuid_3);
    let d4 = inspect_transcript_delta(&proj, id, d3.total_lines, prev_uuid_4);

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
            (&turn.result["result"], &turn.session),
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
    let text = session_text(proj, session);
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

fn answer(turn: &Ended) -> Value {
    let r = &turn.result;
    json!([r["result"], r["errors"], r["is_error"]])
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
    assert_eq!(first.status, NodeStatus::Done, "{first:?}");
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
    assert_eq!(branch.status, NodeStatus::Done, "{branch:?}");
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
    let t4 = say(
        &mut p,
        "What code word did I ask you to remember, and what is the last number you wrote? \
         Reply with just the two.",
        TURN,
    )
    .await;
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
    let t6 = say(
        &mut p,
        "What code word did I ask you to remember, and what did I ask you to do right before \
         this message? Reply in one line.",
        TURN,
    )
    .await;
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

const MOST_IDS: usize = 16;

#[tokio::test]
#[ignore = "real tier: spends quota, needs CLERSE_REAL=1"]
async fn real_capture_compact() {
    let Some(run) = RealRun::start("real_capture_compact", 2 + MOST_IDS as u32) else {
        return;
    };
    let whole = compact_and_cut(&run).await;
    let saved = record::save(&run, whole.process, "compact");
    run.record();
    saved.unwrap_or_else(|e| panic!("{e}"));
    assert!(
        whole
            .new
            .iter()
            .any(|r| r.kind == "system:compact_boundary"),
        "nothing was compacted"
    );
}

async fn compact_and_cut(run: &RealRun) -> Left {
    const ASK: &str = "Which code words did I ask you to remember? Reply with just the words.";
    let proj = record::project(run);
    let args = chat_args("auto", run.model());
    let earlier = [
        "Remember the code word PINEAPPLE. Reply with exactly OK.",
        "Tell me about the river Nile in five sentences. Use no tool.",
        "Tell me about the river Rhine in five sentences. Use no tool.",
        "Tell me about the river Amazon in five sentences. Use no tool.",
    ];
    let mut chat = Direct::spawn(run, &proj, &args);
    let mut session = String::new();
    for prompt in earlier {
        session = say(&mut chat, prompt, TURN).await.session;
    }
    let before = rows(&proj, &session).len();
    let compacted = say(&mut chat, "/compact", TURN).await;
    let after = rows(&proj, &session).len();
    say(
        &mut chat,
        "Also remember the code word WALNUT. Reply with exactly OK.",
        TURN,
    )
    .await;
    let both = say(&mut chat, ASK, TURN).await;
    chat.close().await;
    let whole = left_by(run, &proj, "the chat", None).await;
    fact("/compact: result", answer(&compacted));
    fact("the same process, two messages later", answer(&both));
    fact(
        "sessions: before, /compact, after",
        (&session, &compacted.session, &both.session),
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
        let mut copy = Direct::spawn(run, &proj, &cut);
        let turn = say(&mut copy, ASK, TURN).await;
        copy.close().await;
        fact("cut at", (what, uuid));
        fact("cut: answer", answer(&turn));
        let is_refused = turn.result["is_error"] == true;
        if is_refused {
            continue;
        }
        let copy = left_by(run, &proj, "copy", None).await;
        fact(
            "cut: the copy holds the summary, WALNUT",
            (
                (copy.new.iter()).any(|row| row.marks.contains(&"isCompactSummary")),
                copy.holds("user", "WALNUT"),
            ),
        );
    }

    let mut p = Direct::spawn(run, &proj, &plain_resume_args(run.model(), &session));
    let resumed = say(&mut p, ASK, TURN).await;
    p.close().await;
    left_by(run, &proj, "resumed", Some(&whole)).await;
    fact("resumed: answer", answer(&resumed));

    whole
}

#[tokio::test]
async fn a_real_test_starts_nothing_more_after_a_turn_that_went_wrong() {
    const ENDS: &str = r#"while read -r line; do
        for n in 1 2 3; do echo "{\"type\":\"user\",\"uuid\":\"uuid-$n\"}"; done
        echo '{"type":"result","total_cost_usd":0,"result":"OK"SESSION}'
    done"#;
    let cases = [
        ("read -r line".to_owned(), "did not end"),
        (ENDS.replace("SESSION", ""), "no session id"),
        (
            ENDS.replace("SESSION", r#","session_id":"never-written""#),
            "cannot read the session file never-written",
        ),
    ];
    for (does, says) in cases {
        let scratch = tempfile::tempdir().unwrap();
        let ledger = scratch.path().join("cost-ledger.csv");
        std::fs::write(&ledger, "date,test,model,total_cost_usd\n").unwrap();
        let claude = scratch.path().join("claude");
        std::fs::write(&claude, format!("#!/bin/sh\n{does}\n")).unwrap();
        std::fs::set_permissions(&claude, Permissions::from_mode(0o755)).unwrap();
        let run = RealRun::open("goes_wrong", 18, "haiku", &ledger, &claude).unwrap();
        let run = Arc::new(run);
        let test = tokio::spawn({
            let run = run.clone();
            async move {
                compact_and_cut(&run).await;
            }
        });
        let stopped = test.await;
        assert_eq!(processes(&run), 1, "{says}");
        let why = stopped.expect_err(says).into_panic();
        let why = why.downcast::<String>().expect("a text");
        assert!(why.contains(says), "{why}");
    }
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

const STORES: [&str; 5] = ["projects", "tasks", "file-history", "paste-cache", "debug"];
const BY_PROJECT: [&str; 2] = ["projects", "claude-cli-nodejs"];

struct Traces<'a> {
    run: &'a RealRun,
    login: PathBuf,
    temp: PathBuf,
    cache: PathBuf,
    began: SystemTime,
    history_before: u64,
    words: [(char, String); 5],
    task_lists: Vec<String>,
}

struct Trace {
    path: PathBuf,
    words: Result<String, ErrorKind>,
}

fn rare_word() -> String {
    let mut rest = RandomState::new().hash_one("a word nobody uses");
    let mut letter = |of: &[u8]| {
        let at = rest % of.len() as u64;
        rest /= of.len() as u64;
        char::from(of[at as usize])
    };
    (0..6)
        .flat_map(|_| [letter(b"bdfgklmnprstvz"), letter(b"aeiou")])
        .collect()
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    let all = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let mut all: Vec<PathBuf> = all.map(|entry| entry.path()).collect();
    all.sort();
    all
}

fn is_real_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

fn files_under(path: PathBuf) -> Vec<PathBuf> {
    if is_real_dir(&path) {
        entries(&path).into_iter().flat_map(files_under).collect()
    } else {
        vec![path]
    }
}

fn is_uuid(id: &str) -> bool {
    let groups = id.split('-').map(|group| {
        let hex = group.bytes().all(|b| b.is_ascii_hexdigit());
        if hex { group.len() } else { 0 }
    });
    groups.eq([8, 4, 4, 4, 12])
}

impl<'a> Traces<'a> {
    fn start(run: &'a RealRun) -> Traces<'a> {
        let projects = transcripts_dir(run.dir());
        let login = projects.ancestors().nth(2).expect("the login folder");
        let uid = run.dir().metadata().expect("the run's folder").uid();
        let history = login.join("history.jsonl");
        Traces {
            run,
            login: login.to_owned(),
            temp: PathBuf::from(format!("/tmp/claude-{uid}")),
            cache: directories::BaseDirs::new()
                .expect("the home folder")
                .cache_dir()
                .join("claude-cli-nodejs"),
            began: SystemTime::now(),
            history_before: history.metadata().map_or(0, |m| m.len()),
            words: ['A', 'B', 'C', 'D', 'E'].map(|name| (name, rare_word())),
            task_lists: Vec::new(),
        }
    }

    fn word(&self, name: char) -> &str {
        let found = self.words.iter().find(|(n, _)| *n == name);
        &found.expect("one of the five words").1
    }

    fn sessions(&self) -> Vec<String> {
        let mut ids: Vec<String> = Vec::new();
        for n in 1..=processes(self.run) {
            let out = self.run.dir().join(format!("claude-{n}.ndjson"));
            let Ok(out) = std::fs::read(&out) else {
                fact("no stdout of process", n);
                continue;
            };
            for init in inits(&String::from_utf8_lossy(&out)) {
                let id = init["session_id"].as_str().filter(|id| is_uuid(id));
                ids.extend(
                    id.filter(|id| ids.iter().all(|i| i != id))
                        .map(str::to_owned),
                );
            }
        }
        ids
    }

    fn ids(&self) -> Vec<(String, String)> {
        let key = transcripts_dir(self.run.dir());
        let key = key.file_name().expect("the key of the run's folder");
        let sessions = self.sessions().into_iter().enumerate();
        let lists = self.task_lists.iter().cloned().enumerate();
        std::iter::once((key.to_string_lossy().into_owned(), "<run>".to_owned()))
            .chain(sessions.map(|(n, id)| (id, format!("<session {}>", n + 1))))
            .chain(lists.map(|(n, id)| (id, format!("<task list {}>", n + 1))))
            .collect()
    }

    fn stores(&self) -> Vec<PathBuf> {
        let in_login = STORES.iter().map(|store| self.login.join(store));
        in_login
            .chain([self.temp.clone(), self.cache.clone()])
            .collect()
    }

    fn words_in(&self, path: &Path, from: u64) -> Result<String, ErrorKind> {
        if !(std::fs::symlink_metadata(path).map_err(|e| e.kind())?).is_file() {
            return Err(ErrorKind::Unsupported);
        }
        let mut bytes = Vec::new();
        File::open(path)
            .and_then(|mut file| {
                file.seek(SeekFrom::Start(from))?;
                file.read_to_end(&mut bytes)
            })
            .map_err(|e| e.kind())?;
        let holds = |word: &str| {
            bytes
                .windows(word.len())
                .any(|part| part == word.as_bytes())
        };
        let held = self.words.iter().filter(|(_, word)| holds(word));
        Ok(held.map(|(name, _)| *name).collect())
    }

    fn look(&self, when: &str) -> Vec<Trace> {
        let ids = self.ids();
        let ours = |path: &Path| {
            let path = path.to_string_lossy();
            ids.iter().any(|(id, _)| path.contains(id))
        };
        let label = |path: &Path| {
            let short = path.strip_prefix(&self.login).unwrap_or(path);
            let whole = short.to_string_lossy().into_owned();
            (ids.iter()).fold(whole, |text, (id, name)| text.replace(id, name))
        };
        let mut traces = Vec::new();
        for store in self.stores() {
            let (before, mut unread) = (traces.len(), 0);
            let tops = entries(&store).into_iter();
            let by_project = BY_PROJECT.iter().any(|name| store.ends_with(name));
            let tops = tops.filter(|top| !by_project || ours(top));
            for path in tops.flat_map(files_under) {
                let named = ours(&path);
                let modified = std::fs::symlink_metadata(&path).and_then(|m| m.modified());
                if !named && modified.is_ok_and(|at| at < self.began) {
                    continue;
                }
                let words = self.words_in(&path, 0);
                if !named && !words.as_ref().is_ok_and(|held| !held.is_empty()) {
                    unread += usize::from(words.is_err());
                    continue;
                }
                fact(&format!("{when}: {}", label(&path)), &words);
                traces.push(Trace { path, words });
            }
            fact(
                &format!(
                    "{when}: {}: exists, files of ours, others not read",
                    label(&store)
                ),
                (store.exists(), traces.len() - before, unread),
            );
        }
        let history = self.login.join("history.jsonl");
        fact(
            &format!("{when}: the new rows of history.jsonl"),
            self.words_in(&history, self.history_before),
        );
        traces
    }

    fn move_sessions_into(&self, proj: &Path, kept: &Path) {
        std::fs::create_dir(kept).expect("the folder for the moved session");
        for id in self.sessions() {
            for (what, name) in [("file", format!("{id}.jsonl")), ("folder", id)] {
                let from = transcripts_dir(proj).join(name);
                fact(&format!("the session has a {what}"), from.exists());
                if from.exists() {
                    let mut mv = std::process::Command::new("mv");
                    let moved = mv.arg("--").arg(&from).arg(kept).status();
                    assert!(moved.is_ok_and(|s| s.success()), "the {what} is moved");
                }
            }
        }
    }

    fn remove(&self) {
        let ids = self.ids();
        let told = |what: &str, done: std::io::Result<()>| match done {
            Err(e) if e.kind() != ErrorKind::NotFound => fact(what, e.kind()),
            _ => {}
        };
        for top in self.stores().iter().flat_map(|store| entries(store)) {
            let name = top.file_name().unwrap_or_default().to_string_lossy();
            if is_real_dir(&top) && ids.iter().any(|(id, _)| name.contains(id)) {
                told("not removed: a folder", std::fs::remove_dir_all(&top));
            }
        }
        for trace in self.look("clean-up") {
            told("not removed: a file", std::fs::remove_file(&trace.path));
        }
        for id in self.sessions() {
            let env = self.login.join("session-env").join(id);
            told("not removed: session-env", std::fs::remove_dir(env));
        }
    }
}

impl Drop for Traces<'_> {
    fn drop(&mut self) {
        self.remove();
    }
}

fn task_list_of(first: &Value) -> String {
    format!("clerse-{}-{}", first["id"], first["created_at"])
}

async fn step(c: &mut Client, proj: &Path, node: i64, what: &str, prompt: &str) -> Node {
    let reply = c.send(node, prompt).await;
    let reply = c.ended(reply, TURN).await.expect("the step's turn ends");
    none_works_in(proj).await;
    let tools: Vec<_> = reply.content.tools.iter().map(|t| &t.name).collect();
    fact(&format!("{what}: status, tools"), (&reply.status, tools));
    assert_eq!(reply.status, NodeStatus::Done, "{what}");
    reply
}

fn shortened(key: &str, path: &str) -> String {
    let add = |hash: i32, unit: u16| hash.wrapping_mul(31).wrapping_add(i32::from(unit));
    let mut rest = path.encode_utf16().fold(0, add).unsigned_abs();
    let mut digits = Vec::new();
    while rest > 0 {
        digits.extend(char::from_digit(rest % 36, 36));
        rest /= 36;
    }
    let hash: String = digits.into_iter().rev().collect();
    format!("{}-{hash}", &key[..200])
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

async fn long_folder(run: &RealRun, length: usize) {
    let start = run.dir().join(format!("p{length}"));
    let rest = length - start.as_os_str().len() - 1;
    let cwd = start.join("x".repeat(rest));
    std::fs::create_dir_all(&cwd).expect("the long folder");
    let whole = cwd.to_string_lossy();
    let (key, start) = (transcripts_dir(&cwd), transcripts_dir(&start));
    let projects = key.parent().expect("the folder of all projects");
    let (key, start) = (name_of(&key), name_of(&start));
    let folders = || {
        let names = entries(projects).into_iter().map(|path| name_of(&path));
        let names = names.filter(|name| name.starts_with(&start));
        names.collect::<Vec<_>>()
    };

    for time in 1..=2 {
        let mut p = Direct::spawn(run, &cwd, &chat_args("auto", run.model()));
        say(&mut p, "Reply with exactly OK.", TURN).await;
        p.close().await;
        none_works_in(&cwd).await;
        let out = run.dir().join(format!("claude-{}.ndjson", processes(run)));
        let init = inits(&std::fs::read_to_string(out).expect("its stdout")).pop();
        let memory = &init.expect("an init")["memory_paths"]["auto"];
        let memory = Path::new(memory.as_str().unwrap_or_default());
        let named = memory.parent().map(name_of);
        fact(
            &format!("{length}, start {time}: folders, memory_paths names the only one"),
            (folders().len(), folders().into_iter().eq(named)),
        );
    }
    for name in folders() {
        let same = name.bytes().zip(key.bytes()).take_while(|(a, b)| a == b);
        let same = same.count();
        fact(
            &format!("{length}: letters of cwd_key, of the folder, equal from the start, the rest"),
            (key.len(), name.len(), same, &name[same..]),
        );
        fact(
            &format!("{length}: it is 200 letters of cwd_key and the hash of the path"),
            name == shortened(&key, &whole),
        );
        let files = entries(&projects.join(name)).into_iter();
        for file in files.filter(|p| p.extension().is_some_and(|e| e == "jsonl")) {
            let text = std::fs::read_to_string(&file).expect("a session of the long folder");
            let rows = text
                .lines()
                .map(|l| serde_json::from_str::<Value>(l).expect("a row"));
            let cwds: Vec<Value> = rows.map(|row| row["cwd"].clone()).collect();
            let full = cwds.iter().filter(|cwd| **cwd == *whole).count();
            let without = cwds.iter().filter(|cwd| cwd.is_null()).count();
            fact(
                &format!("{length}: rows, with the whole path as cwd, without a cwd"),
                (cwds.len(), full, without),
            );
        }
    }
}

#[tokio::test]
#[ignore = "real tier: spends quota, needs CLERSE_REAL=1"]
async fn real_capture_where_words_stay() {
    const FILLER: &str = "The river runs on past the old mill and under the new bridge. ";
    let Some(run) = RealRun::start("real_capture_where_words_stay", 12) else {
        return;
    };
    let mut traces = Traces::start(&run);
    let device = |path: &Path| path.metadata().map(|m| m.dev());
    let proj = record::project(&run);
    let (daemon, mut c) = run_daemon(&run).await;
    let keep_none = json!({"scope": "global", "key": "live_memory_mb", "value": 0});
    c.call("settings.set", keep_none).await;
    let (project, root) = c.new_chat(&proj).await;
    let nodes = c.call("node.list", json!({"project_id": project})).await;
    let head = nodes
        .as_array()
        .into_iter()
        .flatten()
        .find(|n| n["id"] == root);
    traces
        .task_lists
        .push(task_list_of(head.expect("the chat's first node")));

    let half = FILLER.repeat(6000 / FILLER.len());
    let long = format!(
        "Remember the code word {}. Reply with exactly OK. All that follows is filler.\n\n{half}{} {half}",
        traces.word('A'),
        traces.word('B'),
    );
    let last = step(&mut c, &proj, root, "A and B", &long).await;
    let write = format!(
        "Use Write to create the file note.txt with this one line: {}\nUse no other tool. Then \
         reply with exactly DONE.",
        traces.word('C')
    );
    let last = step(&mut c, &proj, last.id, "C, written", &write).await;
    let edit = "Use Read on note.txt, then use Edit to put the word \"edited\" and a space before \
                the word in it. Use no other tool. Then reply with exactly DONE.";
    let last = step(&mut c, &proj, last.id, "C, edited", edit).await;
    let print = format!(
        "Use Bash once, with run_in_background true, for this command: echo {}\nUse no other \
         tool. Then reply with exactly DONE.",
        traces.word('D')
    );
    let last = step(&mut c, &proj, last.id, "D", &print).await;
    let plan = format!(
        "Make a plan with one step: use TaskCreate once (load it with ToolSearch first) with the \
         subject \"Look at {}\". Do not begin the step and use no other tool. Then reply with \
         exactly DONE.",
        traces.word('E')
    );
    step(&mut c, &proj, last.id, "E", &plan).await;

    let whole = traces.look("look 1, the processes are gone");
    fact(
        "the temp folder is on the login folder's disk",
        (device(&traces.temp).ok()).map(|temp| Some(temp) == device(&traces.login).ok()),
    );
    traces.move_sessions_into(&proj, &run.dir().join("kept"));
    traces.look("look 2, the session is moved away");

    let next = c
        .call("branch.create", json!({"project_id": project}))
        .await;
    traces.task_lists.push(task_list_of(&next));
    let next = next["id"].as_i64().expect("the new chat's id");
    step(&mut c, &proj, next, "a new chat", "Reply with exactly OK.").await;
    traces.look("look 3, after a new chat");
    daemon.shutdown().await;

    long_folder(&run, 210).await;
    long_folder(&run, 270).await;
    fact("sessions", traces.sessions().len());
    drop(traces);
    run.record();

    let in_session: BTreeSet<char> = (whole.iter())
        .filter(|trace| trace.path.extension().is_some_and(|e| e == "jsonl"))
        .flat_map(|trace| trace.words.iter().flat_map(|held| held.chars()))
        .collect();
    assert!(
        in_session.iter().eq(&['A', 'B', 'C', 'D', 'E']),
        "the session file holds {in_session:?} before it is moved"
    );
}

fn stdout_of(run: &RealRun, session: &str) -> String {
    let newest_first = (1..=processes(run)).rev();
    let mut outs = newest_first.filter_map(|n| {
        let out = run.dir().join(format!("claude-{n}.ndjson"));
        std::fs::read_to_string(out).ok()
    });
    let is_its = |out: &String| inits(out).iter().any(|init| init["session_id"] == session);
    outs.find(is_its).expect("the stdout of the session")
}

fn values(text: &str) -> Vec<Value> {
    text.lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn cards(lines: &[Value]) -> Vec<&Value> {
    let requests = lines.iter().map(|v| &v["request"]);
    requests
        .filter(|r| r["subtype"] == "can_use_tool")
        .map(|r| &r["tool_name"])
        .collect()
}

fn what_came_along(run: &RealRun, proj: &Path, reply: &Node, word: &str, path: &Path) -> bool {
    let session = reply.claude_session_id.as_deref().expect("a session id");
    let out = stdout_of(run, session);
    let session = session_text(proj, session);
    let kind = |row: &Value| {
        [&row["type"], &row["attachment"]["type"]]
            .map(|word| word.as_str().unwrap_or("-"))
            .join(":")
    };
    let holds = |row: &&Value| row.to_string().contains(word);
    let (lines, rows) = (values(&out), values(&session));
    let says = |what: &str| format!("{}: {what}", name_of(path));
    fact(
        &says("CLI"),
        inits(&out).pop().map(|i| i["claude_code_version"].clone()),
    );
    fact(&says("the word is on stdout"), out.contains(word));
    fact(
        &says("the word is in the session file"),
        session.contains(word),
    );
    fact(
        &says("kinds of the rows with the word"),
        rows.iter().filter(holds).map(kind).collect::<Vec<_>>(),
    );
    let blocks = lines
        .iter()
        .flat_map(|v| v["message"]["content"].as_array().into_iter().flatten());
    fact(
        &says("tools called"),
        blocks
            .filter(|b| b["type"] == "tool_use")
            .map(|b| &b["name"])
            .collect::<Vec<_>>(),
    );
    fact(&says("cards"), cards(&lines));
    let at = format!("@{}", path.display());
    rows.iter()
        .any(|v| v["type"] == "user" && v["message"]["content"].to_string().contains(&at))
}

#[tokio::test]
#[ignore = "real tier: spends quota, needs CLERSE_REAL=1"]
async fn real_capture_what_an_at_path_brings_along() {
    let Some(run) = RealRun::start("real_capture_what_an_at_path_brings_along", 4) else {
        return;
    };
    let mut traces = Traces::start(&run);
    let proj = record::project(&run);
    let outside = run.dir().join("outside");
    std::fs::create_dir(&outside).expect("the folder outside of the project");
    let [inside, for_the_user, for_the_chat] = [(&proj, 'A'), (&outside, 'B'), (&outside, 'C')]
        .map(|(folder, name)| {
            let path = folder.join(format!("{name}.txt"));
            std::fs::write(&path, format!("{}\n", traces.word(name))).expect("the file");
            path
        });
    let asks = |at: &str, path: &Path| {
        let path = path.display();
        format!("Reply with exactly the word OK. Use no tool. {at}{path}")
    };

    let (daemon, mut c) = run_daemon_with_agent_tools(&run).await;
    let keep_none = json!({"scope": "global", "key": "live_memory_mb", "value": 0});
    c.call("settings.set", keep_none).await;
    let (project, _) = c.new_chat(&proj).await;
    let mut chats = Vec::new();
    for _ in 1..=3 {
        let first = c.call("branch.create", json!({"project_id": project}));
        let first = first.await;
        traces.task_lists.push(task_list_of(&first));
        chats.push(first["id"].as_i64().expect("the chat's id"));
    }

    let first = step(&mut c, &proj, chats[0], "A", &asks("@", &inside)).await;
    let a_went_out = what_came_along(&run, &proj, &first, traces.word('A'), &inside);
    let second = step(&mut c, &proj, chats[1], "B", &asks("@", &for_the_user)).await;
    let b_went_out = what_came_along(&run, &proj, &second, traces.word('B'), &for_the_user);

    let tool = "mcp__clerse__send_message";
    let text = asks("@", &for_the_chat);
    let send = format!(
        "Call the tool {tool} exactly once with \"to\": {} and as \
         \"text\" the line below, in which you write an at sign in place of the two letters AT \
         and change nothing else. Use no other tool. Then reply with exactly DONE.\n\n{}",
        chats[2],
        asks("AT", &for_the_chat),
    );
    let sender = c.send(first.id, &send).await;
    c.allowed = Some(AllowedCall {
        reply: sender,
        tool: tool.into(),
        input: json!({"to": chats[2], "text": text}),
    });
    let (mut sent, mut answered) = (None, None);
    let both = c.wait_for(LONG_TURN, |e| {
        if let Event::NodeUpdated { node } = e
            && node.role == Role::Assistant
            && node.status != NodeStatus::Streaming
        {
            if node.id == sender {
                sent = Some(node);
            } else if node.id > sender {
                answered = Some(node);
            }
        }
        (sent.is_some() && answered.is_some()).then_some(())
    });
    both.await;
    let nodes = c.call("node.list", json!({"project_id": project})).await;
    daemon.shutdown().await;
    none_works_in(&proj).await;

    let nodes: Vec<Node> = serde_json::from_value(nodes).expect("the nodes");
    let node = |id| nodes.iter().find(|n| n.id == id).expect("a node");
    let c_went_out = answered.as_ref().is_some_and(|answered| {
        let word = traces.word('C');
        what_came_along(&run, &proj, answered, word, &for_the_chat)
    });
    let calls = node(sender).content.tools.iter();
    fact(
        "the sender: tools, is_error, results",
        calls
            .map(|t| (&t.name, t.is_error, &t.result))
            .collect::<Vec<_>>(),
    );
    let session = first.claude_session_id.as_deref();
    let session = session.expect("the sender's session");
    let out = stdout_of(&run, session);
    let offered = inits(&out).pop().map(|init| init["tools"].clone());
    let offered = offered.as_ref().and_then(Value::as_array);
    fact(
        "the sender: its CLI lists the tool",
        offered.is_some_and(|tools| tools.iter().any(|name| name == tool)),
    );
    fact("the sender: cards", cards(&values(&out)));
    fact("the sender: the yes was needed", c.allowed.is_none());
    let sender_knows = session_text(&proj, session).contains(traces.word('C'));
    traces.look("after the messages");
    drop(traces);
    run.record();

    let sent = sent.expect("the sender's reply ends");
    assert_eq!(sent.status, NodeStatus::Done, "the sender");
    let answered = answered.expect("the agent sent the message, and it is answered");
    assert_eq!(answered.status, NodeStatus::Done, "the other chat");
    assert_eq!(answered.parent_id, Some(chats[2]), "it answers chat C");
    let message = node(chats[2]);
    assert_eq!(message.content.text, text);
    let by = WrittenBy {
        writer: Writer::Chat,
        chat: Some(chats[0]),
        reply: Some(sender),
    };
    assert_eq!(message.content.written_by, Some(by));
    assert!(!sender_knows, "the sender's session holds the word of C");
    assert_eq!(
        (a_went_out, b_went_out, c_went_out),
        (true, true, true),
        "each message went out with its @path"
    );
}

#[tokio::test]
#[ignore = "real tier: spends quota, needs CLERSE_REAL=1"]
async fn real_capture_in_which_text_block_an_at_path_is_followed() {
    let Some(run) = RealRun::start("real_capture_in_which_text_block_an_at_path_is_followed", 1)
    else {
        return;
    };
    let traces = Traces::start(&run);
    let proj = record::project(&run);
    let outside = run.dir().join("outside");
    std::fs::create_dir(&outside).expect("the folder outside of the project");
    let mut files: Vec<(&str, String)> = Vec::new();
    let mut at = |what: &'static str| {
        let path = outside.join(format!("{}.txt", files.len()));
        let word = rare_word();
        std::fs::write(&path, format!("{word}\n")).expect("the file");
        files.push((what, word));
        path.display().to_string()
    };
    let ok = "Reply with exactly the word OK. Use no tool.";
    let clerse = "[Written by Clerse: the user wrote nothing of this message.]";
    let messages = [
        vec![
            format!(
                "This message is not from the user:\n\n{ok} @{}",
                at("another's words, in a block before the last")
            ),
            clerse.to_owned(),
        ],
        vec![
            format!(
                "[Earlier conversation]\n\nUser: look at @{}\n\nAssistant: OK\n\n",
                at("the earlier talk, in a block before the last")
            ),
            format!(
                "[End of earlier conversation]\n\n{ok} @{}",
                at("the user's words behind it, in the last block")
            ),
        ],
        vec![
            format!(
                "<attachment kind=\"file\" name=\"a.md\">\nsee @{}\n</attachment>",
                at("an attached file")
            ),
            format!(
                "<attachment kind=\"note\" name=\"a\">\n@{}\n</attachment>",
                at("a note")
            ),
            ok.to_owned(),
        ],
        vec![format!(
            "{ok} @ {} \"@ {}\" (@ {}) @\" {}\"",
            at("last block, a space behind the @"),
            at("last block, a space behind the @, in quotes"),
            at("last block, a space behind the @, in brackets"),
            at("last block, a space behind the @ and its quote"),
        )],
        vec![format!(
            "{ok} \"@{}\" (@{}) @\"{}\"",
            at("last block, in quotes"),
            at("last block, in brackets"),
            at("last block, the path in quotes"),
        )],
    ];
    let mut claude = Direct::spawn(&run, &proj, &chat_args("auto", run.model()));
    let mut session = String::new();
    for blocks in messages {
        let blocks: Vec<_> = (blocks.iter())
            .map(|text| json!({"type": "text", "text": text}))
            .collect();
        claude.send(blocks).await;
        let turn = claude.turn(TURN).await;
        let result = turn.result.expect("the turn ends");
        fact("is_error, asked", (&result["is_error"], turn.asked));
        let id = result["session_id"].as_str().expect("a session id");
        session = id.to_owned();
    }
    claude.close().await;
    let out = stdout_of(&run, &session);
    let version = inits(&out).pop().map(|i| i["claude_code_version"].clone());
    fact("CLI", version);
    let session = values(&session_text(&proj, &session));
    let holds = |word: &str| {
        let rows = session.iter().filter(|row| row.to_string().contains(word));
        rows.map(|row| (row["type"].clone(), row["attachment"]["type"].clone()))
            .collect::<Vec<_>>()
    };
    for (what, word) in &files {
        fact(what, holds(word));
    }
    drop(traces);
    run.record();
}
