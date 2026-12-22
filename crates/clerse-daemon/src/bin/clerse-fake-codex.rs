//! Replay stand-in for `codex app-server` (tests and dev; never spends quota).
//!
//! Env: `FAKE_CODEX_FIXTURE` (a recording from `dev/fixtures/codex/`), `FAKE_CODEX_LOG` (append
//! argv, the names of `OPENAI_*` / `CODEX_*` / `CLERSE_*` variables, and every stdin line),
//! `FAKE_CODEX_DELAY_MS` (pause between lines), `FAKE_CODEX_SILENT` (comma-separated methods that
//! get no answer), `FAKE_CODEX_EXIT_ON` (a method that makes it write to stderr and exit 7),
//! `FAKE_BREAK` (a file): one line comes damaged, or the process dies there (`fake/damage.rs`).
//!
//! A recording is cut into steps: one line the client sent, and all that Codex wrote until the
//! client's next line. A line on stdin plays the first unplayed step with the same method (one
//! for the same thread first), under the request's own id. So a client may leave out steps or mix
//! two threads, but it gets a turn's rest only by doing what the recording did (answer the ask,
//! interrupt, steer).
//!
//! It never invents an outcome: an answer to an ask that differs from the recorded one ends the
//! process with an error, and a request without a step gets an error reply. Four methods are
//! answered without a step because no recording has them: `thread/unsubscribe`;
//! `mcpServerStatus/list`, which names no server;
//! `thread/backgroundTerminals/terminate`, which says `terminated: true` only for a terminal that
//! was named so far and has not ended; and `thread/settings/update`, which gives a thread started
//! here the sandbox that is asked for and reports all of its rights, in the real one's words.

use clerse_daemon::eprintln;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Write};
use std::process::exit;
use std::time::Duration;

#[path = "fake/damage.rs"]
mod damage;

struct Step {
    sent: Value,
    received: Vec<Value>,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args == ["--version"] {
        println!("codex-cli 0.179.0-alpha.5.1");
        return;
    }
    log(&format!("argv {}", args.join(" ")));
    let mut names: Vec<_> = std::env::vars_os()
        .map(|(k, _)| k.to_string_lossy().into_owned())
        .filter(|k| {
            ["OPENAI_", "CODEX_", "CLERSE_"]
                .iter()
                .any(|p| k.starts_with(p))
        })
        .collect();
    names.sort();
    log(&format!("env {}", names.join(" ")));
    if args != ["app-server"] {
        fail(2, "only `app-server` and `--version` are known");
    }

    let path = std::env::var_os("FAKE_CODEX_FIXTURE")
        .unwrap_or_else(|| fail(2, "FAKE_CODEX_FIXTURE is not set"));
    let text = std::fs::read_to_string(path).expect("read FAKE_CODEX_FIXTURE");
    let mut steps = steps(&text);
    let delay = (std::env::var("FAKE_CODEX_DELAY_MS").ok())
        .and_then(|ms| ms.parse().ok())
        .map(Duration::from_millis);
    let silent = std::env::var("FAKE_CODEX_SILENT").unwrap_or_default();
    let exit_on = std::env::var("FAKE_CODEX_EXIT_ON").unwrap_or_default();

    let terminals = RefCell::new(HashSet::new());
    let mut started: HashMap<String, Value> = HashMap::new();
    let mut out = damage::Damaged::new(std::io::stdout().lock());
    let mut write = |message: &Value| {
        note_terminals(message, &mut terminals.borrow_mut());
        if let Some(delay) = delay {
            std::thread::sleep(delay);
        }
        // The daemon closed its end: nobody is left to play to.
        if writeln!(out, "{message}")
            .and_then(|()| out.flush())
            .is_err()
        {
            exit(0);
        }
    };
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        log(&format!("stdin {line}"));
        let message: Value = serde_json::from_str(&line).expect("the client sends JSON");
        let id = &message["id"];
        let Some(method) = message["method"].as_str() else {
            let Some(at) = steps.iter().position(|s| answers(&s.sent, id)) else {
                continue; // an answer to nothing we asked
            };
            let step = steps.remove(at);
            if step.sent["result"] != message["result"] {
                fail(3, "the recording has another answer to this ask");
            }
            step.received.iter().for_each(&mut write);
            continue;
        };
        if method == exit_on {
            fail(7, "told to exit");
        }
        if silent.split(',').any(|m| m == method) {
            continue;
        }
        let Some(at) = find(&steps, &message) else {
            match method {
                "thread/unsubscribe" => write(&json!({ "id": id, "result": {} })),
                "mcpServerStatus/list" => write(&json!({ "id": id, "result": {
                    "data": [], "nextCursor": null } })),
                "thread/backgroundTerminals/terminate" => {
                    let name = message["params"]["processId"].as_str().unwrap_or_default();
                    let terminated = terminals.borrow_mut().remove(name);
                    write(&json!({ "id": id, "result": { "terminated": terminated } }));
                }
                "thread/settings/update" => {
                    write(&json!({ "id": id, "result": {} }));
                    let thread = message["params"]["threadId"].as_str().unwrap_or_default();
                    write(&settings(&started[thread], &message["params"]));
                }
                _ if id.is_null() => {}
                _ => write(&json!({ "id": id, "error": {
                    "code": -32601, "message": format!("fake: no step for {method}") } })),
            }
            continue;
        };
        let step = steps.remove(at);
        let recorded = &step.sent["id"];
        for received in &step.received {
            if let ("thread/start", Some(thread)) =
                (method, received["result"]["thread"]["id"].as_str())
            {
                started.insert(thread.to_owned(), message["params"].clone());
            }
            let is_reply = received.get("method").is_none();
            if is_reply && received["id"] == *recorded {
                let mut reply = received.clone();
                reply["id"] = id.clone();
                write(&reply);
            } else {
                write(received);
            }
        }
    }
    log("exit"); // stdin closed: the daemon is done with this process
}

/// `thread/settings/updated` for a thread that was started with `start` and got `update`.
fn settings(start: &Value, update: &Value) -> Value {
    let cwd = &start["cwd"];
    json!({ "method": "thread/settings/updated", "params": {
        "threadId": update["threadId"],
        "threadSettings": {
            "cwd": cwd,
            "environments": [
                { "environmentId": "local", "cwd": cwd, "runtimeWorkspaceRoots": [cwd] }
            ],
            "approvalPolicy": start["approvalPolicy"],
            "approvalsReviewer": start["approvalsReviewer"],
            "sandboxPolicy": update["sandboxPolicy"],
            "activePermissionProfile": null,
            "model": start["model"],
        },
    } })
}

/// Keeps the names of the terminals that run, from what the client is told.
fn note_terminals(message: &Value, running: &mut HashSet<String>) {
    let name = |v: &Value| v["processId"].as_str().map(str::to_owned);
    let item = name(&message["params"]["item"]);
    match message["method"].as_str() {
        Some("item/started") => running.extend(item),
        Some("item/completed") => {
            item.map(|name| running.remove(&name));
        }
        _ => {
            let listed = message["result"]["data"].as_array();
            running.extend(listed.into_iter().flatten().filter_map(name));
        }
    }
}

fn steps(recording: &str) -> Vec<Step> {
    let mut steps: Vec<Step> = Vec::new();
    for line in recording.lines().filter(|l| !l.trim().is_empty()) {
        let mut entry: Value = serde_json::from_str(line).expect("recordings are JSON lines");
        let message = entry["msg"].take();
        match (entry["dir"].as_str(), steps.last_mut()) {
            (Some("send"), _) => steps.push(Step {
                sent: message,
                received: Vec::new(),
            }),
            (Some("recv"), Some(step)) => step.received.push(message),
            _ => fail(2, "a recording starts with a `send` line"),
        }
    }
    steps
}

fn find(steps: &[Step], message: &Value) -> Option<usize> {
    let same_method = |s: &Step| s.sent["method"] == message["method"];
    let thread = &message["params"]["threadId"];
    let same_thread = |s: &Step| s.sent["params"]["threadId"] == *thread;
    (steps.iter().position(|s| same_method(s) && same_thread(s)))
        .or_else(|| steps.iter().position(same_method))
}

/// Is `sent` the client's answer to Codex's request `id`?
fn answers(sent: &Value, id: &Value) -> bool {
    sent.get("method").is_none() && sent["id"] == *id
}

fn log(line: &str) {
    if let Some(path) = std::env::var_os("FAKE_CODEX_LOG") {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path);
        writeln!(file.expect("open log"), "{line}").expect("write log");
    }
}

fn fail(code: i32, why: &str) -> ! {
    eprintln!("fake-codex: {why}");
    exit(code)
}
