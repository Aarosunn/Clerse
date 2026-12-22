//! Real captures of the CLI behaviour the daemon relies on (`dev/fixtures/claude/README.md`
//! has what each one showed). Each test is one real run on the ledger: Haiku unless it is about
//! a model, the fewest processes that show the behaviour, every permission request denied. Re-run
//! one to re-record its fixture:
//! `CLERSE_REAL=1 cargo test -p clerse-daemon --test real <name> -- --ignored --nocapture`.
//! Each prints the facts it was recorded for (`fact: …`) and asserts only what makes the fixture
//! usable; the free tests that replay the fixtures (`drivers/claude/tests.rs`) pin the shapes.

use crate::client::run_daemon;
use crate::record::{self, Direct, DirectTurn, chat_args};
use crate::run::RealRun;
use clerse_protocol::NodeStatus;
use serde_json::Value;
use std::path::Path;
use std::time::Duration;

/// A turn that runs a subagent takes longer than a one-line reply.
const LONG_TURN: Duration = Duration::from_secs(300);
const TURN: Duration = Duration::from_secs(180);
/// How long a probe that may print nothing (`/clear`, `/model`) is given.
const PROBE: Duration = Duration::from_secs(60);

/// The `system:init` lines of a capture.
fn inits(text: &str) -> Vec<Value> {
    text.lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| v["type"] == "system" && v["subtype"] == "init")
        .collect()
}

fn fact(what: &str, value: impl std::fmt::Debug) {
    eprintln!("fact: {what}: {value:?}");
}

/// (a) A turn whose Task tool runs a subagent: the stream's `parent_tool_use_id` lines, the
/// subagent's model, its tool calls, and whether it can use the Task tools. Nothing is approved:
/// recorded on 2.1.339, the spawn and its Glob/Read inside the project were never asked.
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

/// The lines of `text` that belong to a subagent, as `type parent_tool_use_id`, in order.
fn of_agents(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter_map(|v| {
            let parent = v["parent_tool_use_id"].as_str()?;
            Some(format!("{} {parent}", v["type"].as_str()?))
        })
        .collect()
}

/// An agent in the background: it goes on after the turn that started it has its `result`. What
/// comes then: the agent's own lines, how it ends, and the turn the CLI starts by itself.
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

/// A settings folder without a login: what the CLI says, and that it gives no API status. Costs
/// nothing: it never gets as far as a request.
#[tokio::test]
#[ignore = "real tier: spends quota, needs CLERSE_REAL=1"]
async fn real_capture_not_logged_in() {
    let Some(run) = RealRun::start("real_capture_not_logged_in", 1) else {
        return;
    };
    let proj = record::project(&run);
    // In the project, so that the sanitizer writes its path like the project's.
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

/// An agent that starts an agent: whose `parent_tool_use_id` the inner one's lines carry.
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

/// (b) `--permission-mode auto` with the daemon's own argv: the init's `permissionMode`, and whether a Write and a Bash into the scratch
/// project still reach the permission bridge (denied if they do).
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

/// (b) `--permission-mode plan`, a mode the daemon has no name for (ADR 0023): the init's
/// `permissionMode` on this CLI, and the model that answers.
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

/// `~/.claude/projects/<key>/` entries for `proj` (the CLI's transcripts of that project), to
/// see what a `/clear` adds or removes. Names only; nothing is read.
fn transcripts(proj: &Path) -> Vec<String> {
    let key: String = proj
        .to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let dir = Path::new(&std::env::var("HOME").unwrap_or_default())
        .join(".claude/projects")
        .join(key);
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn session_of(turn: &DirectTurn) -> Option<String> {
    turn.result.as_ref()?["session_id"]
        .as_str()
        .map(str::to_owned)
}

/// (c) For `/clear` (C21): a fresh session's init after a first turn, compared with a resumed
/// one, and what the literal `/clear` does when sent as a message in `-p` stream-json mode. Run
/// in the scratch project with its own sessions only, so whatever `/clear` touches is this
/// capture's own (the transcript dir is listed before and after). Three processes: the first
/// turn + `/clear` + a question; a `--resume --fork-session` of the first session; a fresh one.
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

/// (d) `--model <alias>`: the `model` the init reports. The probe is the local `/model`, which
/// may answer without a model call; if it prints no `result`, a one-word turn follows so the
/// process ends settled (and the alias is checked against the API). Not `/cost`: recorded on
/// 2.1.339 it answers locally ($0) with the account's usage, reset times in the user's time zone
/// and top MCP servers (personal; that capture was not committed).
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

/// (d) `/model` answers `--model fable` locally, so the API never saw the alias: one one-word
/// turn on it, to record whether the API accepts it (a reply) or not (an error result).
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

/// (e) TaskCreate / TaskUpdate under the daemon's own permission flags: a chat turn (`manual` +
/// the stdio bridge) and then a btw on it (`--permission-prompts none`, the chat's task list).
/// Nothing is approved: a control request for a Task tool would show up denied in the capture.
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
