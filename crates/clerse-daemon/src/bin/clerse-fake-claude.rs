//! Replay stand-in for `claude -p` (tests and dev; never spends quota).
//!
//! Env: `FAKE_CLAUDE_FIXTURE` (ndjson to replay; default: the embedded deny fixture),
//! `FAKE_CLAUDE_DELAY_MS` (pause between lines), `FAKE_CLAUDE_LOG` (append argv + every stdin line).
//! `FAKE_CLAUDE_RESUMED_FIXTURE` (ndjson used instead when argv has `--resume`: a resume miss).
//! `FAKE_CLAUDE_CONTEXT` (answer to the daemon's `get_context_usage` request, which arrives after
//! `result`): a path to a `control_response` JSON file (its `request_id` is replaced by the
//! request's), `silent` (never answer), or unset (answer `subtype: "error"`).
//! `FAKE_CLAUDE_ASIDE_FIXTURE` (ndjson used instead when argv has `--permission-prompts`: a btw).
//! `FAKE_CLAUDE_ASIDE_RESUMED_FIXTURE` (a btw's fixture when argv also has `--resume`: a resume miss).
//! `FAKE_CLAUDE_NO_READ` (set: never read stdin, just sleep: a process that stalls its writer).
//! `FAKE_CLAUDE_HOLD` (set: a fixture that ends without `result` keeps the process up until stdin
//! closes, as a CLI still thinking; unset, it exits 2 like a crashed one).
//! `FAKE_CLAUDE_IDLE_FIXTURE` (ndjson written once, 400 ms after the first context answer, with no
//! user message pending: output of an idle process, e.g. `bg_idle.ndjson`; with
//! `FAKE_CLAUDE_CONTEXT=silent`: at once, instead of that answer).
//! Protocol: read the prompt line, replay the fixture; after each `control_request` block until
//! the matching `control_response` arrives; after `result` answer context requests and, like the
//! real CLI (recorded: `multiturn.ndjson`), replay the fixture again for every further `user`
//! line on stdin, in the same session (same `session_id`) until stdin EOF, then exit 0.
//! Every `assistant` line gets `uuid` = `u-<session_id>-<turn number, from 1>` (the real CLI
//! always writes one; a fork resumes at it with `--resume-session-at`).

use serde_json::Value;
use std::io::{BufRead, Write};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const DEFAULT_FIXTURE: &str = include_str!("../../../../dev/fixtures/claude/deny.ndjson");

fn main() {
    let log_path = std::env::var_os("FAKE_CLAUDE_LOG");
    let log = |line: &str| {
        if let Some(p) = &log_path {
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(p)
                .expect("open log");
            writeln!(f, "{line}").expect("write log");
        }
    };
    let argv: Vec<String> = std::env::args().skip(1).collect();
    log(&format!("argv {}", argv.join(" ")));
    log(&format!("pid {}", std::process::id()));
    // The task list the daemon chose (ADR 0010); empty when unset.
    log(&format!(
        "task_list {}",
        std::env::var("CLAUDE_CODE_TASK_LIST_ID").unwrap_or_default()
    ));

    let resumed = argv.iter().any(|a| a == "--resume");
    // A side question (btw) is the one spawn with `--permission-prompts`: its own fixture.
    let aside = argv.iter().any(|a| a == "--permission-prompts");
    let var = if aside && resumed && std::env::var_os("FAKE_CLAUDE_ASIDE_RESUMED_FIXTURE").is_some()
    {
        "FAKE_CLAUDE_ASIDE_RESUMED_FIXTURE"
    } else if aside && std::env::var_os("FAKE_CLAUDE_ASIDE_FIXTURE").is_some() {
        "FAKE_CLAUDE_ASIDE_FIXTURE"
    } else if resumed && std::env::var_os("FAKE_CLAUDE_RESUMED_FIXTURE").is_some() {
        "FAKE_CLAUDE_RESUMED_FIXTURE"
    } else {
        "FAKE_CLAUDE_FIXTURE"
    };
    let fixture = match std::env::var_os(var) {
        Some(p) => std::fs::read_to_string(&p).expect("read FAKE_CLAUDE_FIXTURE"),
        None => DEFAULT_FIXTURE.to_owned(),
    };
    let delay = std::env::var("FAKE_CLAUDE_DELAY_MS")
        .ok()
        .and_then(|s| s.parse().ok())
        .map(Duration::from_millis);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let session_id = format!("fake-{}-{nanos}", std::process::id());

    if std::env::var_os("FAKE_CLAUDE_NO_READ").is_some() {
        std::thread::sleep(Duration::from_secs(600));
        return;
    }
    let stdin = std::io::stdin();
    let mut input = stdin.lock().lines();
    let mut next_stdin = || {
        let line = input.next()?.ok()?;
        log(&format!("stdin {line}"));
        Some(line)
    };
    if next_stdin().is_none() {
        eprintln!("fake-claude: no prompt on stdin");
        std::process::exit(1);
    }

    let mut out = std::io::stdout().lock();
    let mut idle = std::env::var_os("FAKE_CLAUDE_IDLE_FIXTURE");
    let mut turn_no = 0;
    'turns: loop {
        turn_no += 1;
        for raw in fixture.lines().filter(|l| !l.trim().is_empty()) {
            if let Some(d) = delay {
                std::thread::sleep(d);
            }
            let mut v: Value = serde_json::from_str(raw).expect("fixture lines are JSON");
            if v.get("session_id").is_some() {
                v["session_id"] = session_id.clone().into();
            }
            if v["type"] == "assistant" {
                v["uuid"] = format!("u-{session_id}-{turn_no}").into();
            }
            writeln!(out, "{v}")
                .and_then(|_| out.flush())
                .expect("stdout");
            match v["type"].as_str() {
                Some("control_request") => {
                    let want = v["request_id"].clone();
                    loop {
                        let Some(line) = next_stdin() else {
                            eprintln!(
                                "fake-claude: stdin closed while waiting for a control_response"
                            );
                            std::process::exit(1);
                        };
                        let r: Value = serde_json::from_str(&line).unwrap_or_default();
                        if r["type"] == "control_response" && r["response"]["request_id"] == want {
                            break;
                        }
                    }
                }
                Some("result") => {
                    let ctx = std::env::var("FAKE_CLAUDE_CONTEXT").ok();
                    while let Some(line) = next_stdin() {
                        let r: Value = serde_json::from_str(&line).unwrap_or_default();
                        if r["type"] == "user" {
                            continue 'turns; // the next message of this session
                        }
                        if r["request"]["subtype"] != "get_context_usage" {
                            continue;
                        }
                        if ctx.as_deref() == Some("silent") {
                            wake(&mut idle, &mut out); // while the daemon still waits for the answer
                            continue;
                        }
                        let reply = match &ctx {
                            Some(path) => {
                                let text = std::fs::read_to_string(path)
                                    .expect("read FAKE_CLAUDE_CONTEXT");
                                let mut v: Value =
                                    serde_json::from_str(&text).expect("context JSON");
                                v["response"]["request_id"] = r["request_id"].clone();
                                v
                            }
                            None => serde_json::json!({"type": "control_response", "response": {
                            "request_id": r["request_id"], "subtype": "error", "error": "fake: no context"}}),
                        };
                        writeln!(out, "{reply}")
                            .and_then(|_| out.flush())
                            .expect("stdout");
                        if idle.is_some() {
                            std::thread::sleep(Duration::from_millis(400));
                            wake(&mut idle, &mut out);
                        }
                    }
                    log("exit"); // stdin closed: the daemon is done with this process
                    return;
                }
                _ => {}
            }
        }
        if std::env::var_os("FAKE_CLAUDE_HOLD").is_some() {
            while next_stdin().is_some() {}
        }
        // Fixture without a result line: exit like a crashed CLI would.
        eprintln!("fake-claude: fixture ended without a result");
        std::process::exit(2);
    }
}

/// Writes the idle fixture, once: a turn nobody sent for.
fn wake(idle: &mut Option<std::ffi::OsString>, out: &mut impl Write) {
    let Some(p) = idle.take() else { return };
    for l in std::fs::read_to_string(p).expect("idle fixture").lines() {
        let _ = writeln!(out, "{l}").and_then(|_| out.flush());
    }
}
