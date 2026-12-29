//! Replay stand-in for `codex app-server` (tests and dev; never spends quota). What it plays and its variables:
//! docs/spec/DRIVERS.md §10.

use clerse_daemon::eprintln;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, Write};
use std::process::exit;
use std::time::Duration;

#[path = "fake/damage.rs"]
mod damage;

#[path = "fake/recording.rs"]
mod recording;
use recording::{find, steps};

const LOG: &str = "FAKE_CODEX_LOG";
const COMMAND_AFTER: Duration = Duration::from_millis(30);

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args == ["--version"] {
        println!("codex-cli 0.179.0-alpha.5.1");
        return;
    }
    recording::log(LOG, &format!("argv {}", args.join(" ")));
    let mut names: Vec<_> = std::env::vars_os()
        .map(|(k, _)| k.to_string_lossy().into_owned())
        .filter(|k| {
            ["OPENAI_", "CODEX_", "CLERSE_"]
                .iter()
                .any(|p| k.starts_with(p))
        })
        .collect();
    names.sort();
    recording::log(LOG, &format!("env {}", names.join(" ")));
    if args != ["app-server"] {
        fail(2, "only `app-server` and `--version` are known");
    }

    let path = std::env::var_os("FAKE_CODEX_FIXTURE")
        .unwrap_or_else(|| fail(2, "FAKE_CODEX_FIXTURE is not set"));
    let text = std::fs::read_to_string(path).expect("read FAKE_CODEX_FIXTURE");
    let mut steps = steps(&text);
    let silent = std::env::var("FAKE_CODEX_SILENT").unwrap_or_default();
    let refuse = std::env::var("FAKE_CODEX_REFUSE").unwrap_or_default();
    let exit_on = std::env::var("FAKE_CODEX_EXIT_ON").unwrap_or_default();
    let forks_stay = std::env::var_os("FAKE_CODEX_FORKS_STAY").is_some();
    let writes = std::env::var("FAKE_CODEX_WRITES").unwrap_or_default();
    let mut writes = writes.split(';').enumerate();

    let terminals = RefCell::new(BTreeMap::new());
    let mut started: HashMap<String, Value> = HashMap::new();
    let mut opened = started.clone();
    let mut out = damage::Damaged::new(std::io::stdout().lock());
    let mut write = |message: &Value| {
        note_terminals(message, &mut terminals.borrow_mut());
        if writeln!(out, "{message}")
            .and_then(|()| out.flush())
            .is_err()
        {
            exit(0);
        }
    };
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        recording::log(LOG, &format!("stdin {line}"));
        let message: Value = serde_json::from_str(&line).expect("the client sends JSON");
        let id = &message["id"];
        let Some(method) = message["method"].as_str() else {
            let Some(at) = steps.iter().position(|s| answers(&s.sent, id)) else {
                continue;
            };
            let step = steps.remove(at);
            if step.sent["result"] != message["result"] {
                fail(3, "the recording has another answer to this ask");
            }
            step.received.iter().for_each(&mut write);
            continue;
        };
        let thread = message["params"]["threadId"].as_str().unwrap_or_default();
        let cwd = started.get(thread).and_then(|s| s["cwd"].as_str());
        if method == "turn/start"
            && let Some(cwd) = cwd
            && let Some((turn, names)) = writes.next()
        {
            std::thread::sleep(COMMAND_AFTER);
            for name in names.split(',').filter(|n| !n.is_empty()) {
                let path = std::path::Path::new(cwd).join(name);
                std::fs::write(path, format!("turn {turn}\n")).expect("write FAKE_CODEX_WRITES");
            }
        }
        if method == exit_on {
            fail(7, "told to exit");
        }
        if silent.split(',').any(|m| m == method) {
            continue;
        }
        if refuse.split(',').any(|m| m == method) {
            let error = json!({ "code": -32001, "message": "fake: told to refuse" });
            write(&json!({ "id": id, "error": error }));
            continue;
        }
        let Some(at) = find(&steps, &message, "threadId") else {
            match method {
                "thread/unsubscribe" => {
                    write(&json!({ "id": id, "result": { "status": "unsubscribed" } }));
                }
                "thread/inject_items" => write(&json!({ "id": id, "result": {} })),
                "mcpServerStatus/list" => write(&json!({ "id": id, "result": {
                    "data": [], "nextCursor": null } })),
                "thread/backgroundTerminals/terminate" => {
                    let name = message["params"]["processId"].as_str().unwrap_or_default();
                    let terminated = terminals.borrow_mut().remove(name).is_some();
                    write(&json!({ "id": id, "result": { "terminated": terminated } }));
                }
                "thread/backgroundTerminals/list" => {
                    let thread = &message["params"]["threadId"];
                    let mut here: Vec<Value> = (terminals.borrow().values())
                        .filter(|t| t["threadId"] == *thread)
                        .cloned()
                        .collect();
                    for terminal in &mut here {
                        terminal.as_object_mut().unwrap().remove("threadId");
                    }
                    write(&json!({ "id": id, "result": { "data": here, "nextCursor": null } }));
                }
                "thread/settings/update" => {
                    write(&json!({ "id": id, "result": {} }));
                    let thread = message["params"]["threadId"].as_str().unwrap_or_default();
                    write(&settings(&opened[thread], &message["params"]));
                }
                _ if id.is_null() => {}
                _ => write(&json!({ "id": id, "error": {
                    "code": -32601, "message": format!("fake: no step for {method}") } })),
            }
            continue;
        };
        let mut step = steps.remove(at);
        let recorded = &step.sent["id"];
        let mut asked = message["params"].clone();
        if forks_stay && let Some(source) = opened.get(thread) {
            asked["cwd"] = source["cwd"].clone();
        }
        for received in &mut step.received {
            if let Some(thread) = received["result"]["thread"]["id"].as_str() {
                opened.insert(thread.to_owned(), asked.clone());
                if method == "thread/start" {
                    started.insert(thread.to_owned(), asked.clone());
                }
                if asked["cwd"].is_string() {
                    opens_in(&asked, &mut received["result"]);
                }
            }
            let is_reply = received.get("method").is_none();
            if is_reply && received["id"] == *recorded {
                received["id"] = id.clone();
                write(received);
            } else {
                write(received);
            }
        }
    }
    recording::log(LOG, "exit");
}

fn also_in(asked: &Value) -> &[Value] {
    let roots = &asked["config"]["sandbox_workspace_write"]["writable_roots"];
    roots.as_array().map_or(&[], Vec::as_slice)
}

fn opens_in(asked: &Value, reply: &mut Value) {
    let cwd = &asked["cwd"];
    let recorded = std::mem::replace(&mut reply["cwd"], cwd.clone());
    if let Some(roots) = reply["runtimeWorkspaceRoots"].as_array_mut() {
        for root in roots.iter_mut().filter(|r| **r == recorded) {
            *root = cwd.clone();
        }
        roots.extend_from_slice(also_in(asked));
    }
    if reply["sandbox"]["type"] == "workspaceWrite" {
        reply["sandbox"]["writableRoots"] = json!(also_in(asked));
    }
}

fn settings(start: &Value, update: &Value) -> Value {
    let cwd = &start["cwd"];
    let roots: Vec<_> = [cwd].into_iter().chain(also_in(start)).collect();
    json!({ "method": "thread/settings/updated", "params": {
        "threadId": update["threadId"],
        "threadSettings": {
            "cwd": cwd,
            "environments": [
                { "environmentId": "local", "cwd": cwd, "runtimeWorkspaceRoots": roots }
            ],
            "approvalPolicy": start["approvalPolicy"],
            "approvalsReviewer": start["approvalsReviewer"],
            "sandboxPolicy": update["sandboxPolicy"],
            "activePermissionProfile": null,
            "model": start["model"],
        },
    } })
}

fn note_terminals(message: &Value, running: &mut BTreeMap<String, Value>) {
    let name = |v: &Value| v["processId"].as_str().map(str::to_owned);
    let item = &message["params"]["item"];
    match (message["method"].as_str(), name(item)) {
        (Some("item/started"), Some(name)) => {
            let entry = json!({
                "threadId": message["params"]["threadId"],
                "itemId": item["id"],
                "processId": name,
                "command": item["command"],
                "cwd": item["cwd"],
                "osPid": null,
                "cpuPercent": null,
                "rssKb": null,
            });
            running.insert(name, entry);
        }
        (Some("item/completed"), Some(name)) => {
            running.remove(&name);
        }
        (Some(_), _) => {}
        (None, _) => {
            for listed in message["result"]["data"].as_array().into_iter().flatten() {
                if let Some(name) = name(listed) {
                    running.entry(name).or_insert_with(|| listed.clone());
                }
            }
        }
    }
}

fn answers(sent: &Value, id: &Value) -> bool {
    sent.get("method").is_none() && sent["id"] == *id
}

fn fail(code: i32, why: &str) -> ! {
    eprintln!("fake-codex: {why}");
    exit(code)
}
