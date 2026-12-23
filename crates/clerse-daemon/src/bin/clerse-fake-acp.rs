//! Replay stand-in for `agy acp` (tests and dev; never spends quota). What it plays and its variables:
//! docs/spec/DRIVERS.md §10.

use clerse_daemon::eprintln;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::process::exit;

const ENV: [&str; 5] = ["GEMINI_", "GOOGLE_", "ANTIGRAVITY_", "AGY_", "CLERSE_"];

#[path = "fake/recording.rs"]
mod recording;
use recording::{Step, steps};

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
            if writeln!(out, "{reply}").and_then(|()| out.flush()).is_err() {
                exit(0);
            }
        }
    }
    log("exit");
}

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
