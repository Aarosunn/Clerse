//! Replay stand-in for `claude -p` (tests and dev; never spends quota).
//!
//! Env: `FAKE_CLAUDE_FIXTURE` (ndjson to replay; default: the embedded deny fixture),
//! `FAKE_CLAUDE_DELAY_MS` (pause between lines), `FAKE_CLAUDE_LOG` (append argv + every stdin line).
//! Protocol: read the prompt line, replay the fixture; after each `control_request` block until
//! the matching `control_response` arrives; after `result` wait for stdin EOF, then exit 0.

use serde_json::Value;
use std::io::{BufRead, Write};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const DEFAULT_FIXTURE: &str = include_str!("../../../../fixtures/claude/deny.ndjson");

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

    let fixture = match std::env::var_os("FAKE_CLAUDE_FIXTURE") {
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
    for raw in fixture.lines().filter(|l| !l.trim().is_empty()) {
        if let Some(d) = delay {
            std::thread::sleep(d);
        }
        let mut v: Value = serde_json::from_str(raw).expect("fixture lines are JSON");
        if v.get("session_id").is_some() {
            v["session_id"] = session_id.clone().into();
        }
        writeln!(out, "{v}")
            .and_then(|_| out.flush())
            .expect("stdout");
        match v["type"].as_str() {
            Some("control_request") => {
                let want = v["request_id"].clone();
                loop {
                    let Some(line) = next_stdin() else {
                        eprintln!("fake-claude: stdin closed while waiting for a control_response");
                        std::process::exit(1);
                    };
                    let r: Value = serde_json::from_str(&line).unwrap_or_default();
                    if r["type"] == "control_response" && r["response"]["request_id"] == want {
                        break;
                    }
                }
            }
            Some("result") => {
                while next_stdin().is_some() {}
                return;
            }
            _ => {}
        }
    }
    // Fixture without a result line: exit like a crashed CLI would.
    eprintln!("fake-claude: fixture ended without a result");
    std::process::exit(2);
}
