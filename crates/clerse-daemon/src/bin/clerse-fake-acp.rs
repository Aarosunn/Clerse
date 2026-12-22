//! Replay stand-in for `agy acp` (tests and dev; never spends quota).
//!
//! Env: `FAKE_ACP_FIXTURE` (a recording from `dev/fixtures/agy/`, or a script in its format),
//! `FAKE_ACP_LOG` (append argv, the names of `GEMINI_*` / `GOOGLE_*` / `ANTIGRAVITY_*` / `AGY_*` /
//! `CLERSE_*` variables, and every stdin line), `FAKE_ACP_SILENT` (comma-separated methods that get
//! no answer), `FAKE_ACP_EXIT_ON` (a method that makes it write to stderr and exit 7),
//! `FAKE_ACP_USAGE` (a file with the answer to `usage --json`; without it that fails).
//!
//! It plays as `clerse-fake-codex` does: a line on stdin plays the first unplayed step with the same
//! method (one for the same session first), or the step that answers the same ask. One thing
//! differs. In ACP the reply to a prompt comes after the answers to its asks, so in a later step:
//! a reply gets the id that the client really used for the request, whichever step it is in.
//!
//! It never invents an outcome: an answer to an ask that differs from the recorded one ends the
//! process with an error, and a request without a step gets an error reply. Two methods are answered
//! without a step because no recording has them: `session/close`, and
//! `session/set_config_option`, which changes the setting in what the session was opened with and
//! returns all of them. A copy whose recorded reply names no settings has those of its original.

use clerse_daemon::eprintln;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::process::exit;

const ENV: [&str; 5] = ["GEMINI_", "GOOGLE_", "ANTIGRAVITY_", "AGY_", "CLERSE_"];

struct Step {
    sent: Value,
    received: Vec<Value>,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args == ["--version"] {
        println!("1.6.0");
        return;
    }
    log(&format!("argv {}", args.join(" ")));
    let mut names: Vec<_> = std::env::vars_os()
        .map(|(k, _)| k.to_string_lossy().into_owned())
        .filter(|k| ENV.iter().any(|p| k.starts_with(p)))
        .collect();
    names.sort();
    log(&format!("env {}", names.join(" ")));
    if args.starts_with(&["usage".into(), "--json".into()]) {
        let path = std::env::var_os("FAKE_ACP_USAGE")
            .unwrap_or_else(|| fail(2, "FAKE_ACP_USAGE is not set"));
        println!(
            "{}",
            std::fs::read_to_string(path).expect("read FAKE_ACP_USAGE")
        );
        return;
    }
    if args.first().is_none_or(|a| a != "acp") {
        fail(2, "only `acp`, `usage --json` and `--version` are known");
    }

    let path = std::env::var_os("FAKE_ACP_FIXTURE")
        .unwrap_or_else(|| fail(2, "FAKE_ACP_FIXTURE is not set"));
    let text = std::fs::read_to_string(path).expect("read FAKE_ACP_FIXTURE");
    let mut steps = steps(&text);
    let silent = std::env::var("FAKE_ACP_SILENT").unwrap_or_default();
    let exit_on = std::env::var("FAKE_ACP_EXIT_ON").unwrap_or_default();

    // The recorded id of each request that was played, and the one the client used.
    let mut ids: Vec<(Value, Value)> = Vec::new();
    let mut settings: HashMap<String, Value> = HashMap::new();
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        log(&format!("stdin {line}"));
        let message: Value = serde_json::from_str(&line).expect("the client sends JSON");
        let id = &message["id"];
        let method = message["method"].as_str();
        if method.is_some_and(|m| m == exit_on) {
            fail(7, "told to exit");
        }
        if method.is_some_and(|m| silent.split(',').any(|s| s == m)) {
            continue;
        }
        let at = match method {
            Some(_) => find(&steps, &message),
            None => {
                (steps.iter()).position(|s| s.sent.get("method").is_none() && s.sent["id"] == *id)
            }
        };
        let replies = match (at, method) {
            (Some(at), _) => {
                let step = steps.remove(at);
                if method.is_none() && step.sent["result"] != message["result"] {
                    fail(3, "the recording has another answer to this ask");
                }
                if method.is_some() {
                    ids.push((step.sent["id"].clone(), id.clone()));
                }
                step.received
            }
            (None, Some("session/close")) => vec![json!({ "id": id, "result": {} })],
            (None, Some("session/set_config_option")) => vec![set(&mut settings, &message)],
            (None, Some(_)) if !id.is_null() => vec![json!({ "id": id, "error": {
                "code": -32601, "message": format!("fake: no step for {}", message["method"]) } })],
            // A notification, or an answer to nothing we asked.
            (None, _) => Vec::new(),
        };
        for mut reply in replies {
            if reply.get("method").is_none() {
                if at.is_some()
                    && let Some((_, now)) = ids.iter().rev().find(|(was, _)| *was == reply["id"])
                {
                    reply["id"] = now.clone();
                }
                if let Some(session) = reply["result"]["sessionId"].as_str() {
                    let mut options = reply["result"]["configOptions"].clone();
                    if options.is_null()
                        && let Some(from) = message["params"]["sessionId"].as_str()
                    {
                        options = settings.get(from).cloned().unwrap_or_default();
                    }
                    settings.insert(session.to_owned(), options);
                }
            }
            reply["jsonrpc"] = json!("2.0");
            // The daemon closed its end: nobody is left to play to.
            if writeln!(out, "{reply}").and_then(|()| out.flush()).is_err() {
                exit(0);
            }
        }
    }
    log("exit"); // stdin closed: the daemon is done with this process
}

/// Changes a setting; returns the reply.
fn set(settings: &mut HashMap<String, Value>, request: &Value) -> Value {
    let params = &request["params"];
    let session = params["sessionId"].as_str().unwrap_or_default();
    let options = settings.get_mut(session).and_then(Value::as_array_mut);
    let option = (options.into_iter().flatten()).find(|o| o["id"] == params["configId"]);
    let known = |o: &&mut Value| {
        let values = o["options"].as_array().into_iter().flatten();
        values.into_iter().any(|v| v["value"] == params["value"])
    };
    match option.filter(known) {
        Some(option) => {
            option["currentValue"] = params["value"].clone();
            json!({ "id": request["id"], "result": { "configOptions": settings[session] } })
        }
        None => json!({ "id": request["id"], "error": {
            "code": -32602, "message": "fake: no such setting" } }),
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
    let session = &message["params"]["sessionId"];
    let same_session = |s: &Step| s.sent["params"]["sessionId"] == *session;
    (steps.iter().position(|s| same_method(s) && same_session(s)))
        .or_else(|| steps.iter().position(same_method))
}

fn log(line: &str) {
    if let Some(path) = std::env::var_os("FAKE_ACP_LOG") {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path);
        writeln!(file.expect("open log"), "{line}").expect("write log");
    }
}

fn fail(code: i32, why: &str) -> ! {
    eprintln!("fake-acp: {why}");
    exit(code)
}
