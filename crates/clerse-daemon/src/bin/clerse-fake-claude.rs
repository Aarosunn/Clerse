//! Replay stand-in for `claude -p` (tests and dev; never spends quota).
//!
//! Env: `FAKE_CLAUDE_FIXTURE` (ndjson to replay; default: the embedded deny fixture),
//! `FAKE_CLAUDE_DELAY_MS` (pause between lines), `FAKE_CLAUDE_LOG` (append argv + every stdin line).
//! `FAKE_CLAUDE_RESUMED_FIXTURE` (ndjson used instead when argv has `--resume`: a resume miss).
//! `FAKE_CLAUDE_CONTEXT` (answer to the daemon's `get_context_usage` request, which arrives after
//! `result`): a path to a `control_response` JSON file (its `request_id` is replaced by the
//! request's), `silent` (never answer), or unset or no such file (answer `subtype: "error"`).
//! `FAKE_CLAUDE_USAGE` (what it says to `get_usage`): a path to the JSON that stands in the answer's
//! `response`, else as `FAKE_CLAUDE_CONTEXT`. Both files are read at each request.
//! `FAKE_CLAUDE_MODELS` (what it says to `initialize`): as `FAKE_CLAUDE_USAGE`; unset: `fake/initialize.json`,
//! whose account is made up.
//! `FAKE_CLAUDE_ASIDE_FIXTURE` (ndjson used instead when argv has `--permission-prompts`: a btw).
//! `FAKE_CLAUDE_ASIDE_RESUMED_FIXTURE` (a btw's fixture when argv also has `--resume`: a resume miss).
//! `FAKE_CLAUDE_NO_READ` (set: never read stdin, just sleep: a process that stalls its writer).
//! `FAKE_CLAUDE_HOLD` (set: a fixture that ends without `result` keeps the process up until stdin
//! closes, as a CLI still thinking; unset, it exits 2 like a crashed one).
//! `FAKE_CLAUDE_DEAF` (set: never answer an `interrupt`).
//! `FAKE_CLAUDE_IDLE_FIXTURE` (ndjson written once, 400 ms after the first context answer, with no
//! user message pending: output of an idle process, e.g. `bg_idle.ndjson`; with
//! `FAKE_CLAUDE_CONTEXT=silent`: at once, instead of that answer).
//! `FAKE_CLAUDE_LATER_FIXTURE` (ndjson used instead from a process's second turn on).
//! `FAKE_CLAUDE_SHELLS` (a folder): a background task the fixture starts (`task_started` with
//! `is_backgrounded`) runs until the file `<task>.end` is there, which holds its exit code. Its end
//! is told as the real CLI does (recorded 2026-12-22, CLI 2.1.355): at once, and with a turn of the
//! CLI's own as soon as none runs, which waits 5 s for an `interrupt`. `stop_task` ends one too,
//! without a turn. What runs is listed at every change (`background_tasks_changed`), and an
//! `interrupt` ends every agent among it (recorded: `interrupt_agents.ndjson`).
//! `FAKE_CLAUDE_OWN_FIXTURE` (ndjson replayed as such a turn of the CLI's own, from its `init` on).
//! `FAKE_CLAUDE_HANDBACK` (set: an agent that ends hands its report over: that turn's origin is a `peer`,
//! and an empty one follows; recorded 2026-12-22, CLI 2.1.356).
//! `FAKE_CLAUDE_OWN_DELAY_MS` (pause before each turn of the CLI's own).
//! `FAKE_CLAUDE_OWN_SIGN` (a file: no turn of the CLI's own begins before it is there).
//! `FAKE_BREAK` (a file): one line comes damaged, or the process dies there (`fake/damage.rs`).
//! Protocol: read the prompt line (requests before it are answered, as the real CLI does), replay the fixture; after each `control_request` block until
//! the matching `control_response` arrives; after `result` answer context requests and, like the
//! real CLI (recorded: `multiturn.ndjson`), replay the fixture again for every further `user`
//! line on stdin, in the same session (same `session_id`) until stdin EOF, then exit 0.
//! An `interrupt` during a turn ends it as the real CLI does (recorded 2026-12-22, CLI 2.1.354): its
//! `control_response`, a user line that says so, and an error `result` whose `terminal_reason` is
//! `aborted_streaming`; the process then takes the next message. While it waits for an answer
//! (recorded: `interrupt_ask.ndjson`, `interrupt_agent_ask.ndjson`): it takes the request back first
//! and fails the call, or ends the agent that asked. Between turns it ends the agents, and no turn follows.
//! Every `assistant` line gets `uuid` = `u-<session_id>-<turn number, from 1>` (the real CLI
//! always writes one; a fork resumes at it with `--resume-session-at`).

use clerse_daemon::eprintln;
use serde_json::Value;
use std::collections::VecDeque;
use std::io::{BufRead, Write};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[path = "fake/damage.rs"]
mod damage;

const INITIALIZE: &str = include_str!("fake/initialize.json");
const DEFAULT_FIXTURE: &str = include_str!("../../../../dev/fixtures/claude/deny.ndjson");

/// Stdin, read by a thread, so that an `interrupt` is seen while a turn is replayed.
struct Input<L: Fn(&str)> {
    lines: Receiver<String>,
    shells: Shells,
    /// The `control_request` lines that got no answer yet.
    asks: Vec<Value>,
    /// Came during the replay and was no `interrupt`.
    later: VecDeque<String>,
    log: L,
    deaf: bool,
}

impl<L: Fn(&str)> Input<L> {
    fn new(log: L) -> Self {
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            lines,
            shells: Shells::default(),
            asks: vec![],
            later: VecDeque::new(),
            log,
            deaf: std::env::var_os("FAKE_CLAUDE_DEAF").is_some(),
        }
    }

    /// The next line; `None`: stdin is closed.
    fn next(&mut self) -> Option<String> {
        loop {
            match self.next_within(Duration::from_secs(3600)) {
                Ok(line) => return Some(line),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return None,
            }
        }
    }

    fn next_within(&mut self, wait: Duration) -> Result<String, RecvTimeoutError> {
        if let Some(line) = self.later.pop_front() {
            return Ok(line);
        }
        let line = self.lines.recv_timeout(wait)?;
        (self.log)(&format!("stdin {line}"));
        let v: Value = serde_json::from_str(&line).unwrap_or_default();
        if v["type"] == "control_response" {
            self.asks
                .retain(|a| a["request_id"] != v["response"]["request_id"]);
        }
        Ok(line)
    }

    /// The id of the `interrupt` in `line`, if it is one that gets an answer.
    fn interrupt(&self, line: &str) -> Option<Value> {
        let v: Value = serde_json::from_str(line).unwrap_or_default();
        (v["request"]["subtype"] == "interrupt" && !self.deaf).then(|| v["request_id"].clone())
    }

    /// Waits for `pause`, or less if an `interrupt` comes: its id.
    fn interrupted(&mut self, pause: Duration) -> Option<Value> {
        let until = Instant::now() + pause;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(line) => {
                    (self.log)(&format!("stdin {line}"));
                    if let Some(id) = self.interrupt(&line) {
                        return Some(id);
                    }
                    self.later.push_back(line);
                }
                Err(RecvTimeoutError::Timeout) => return None,
                Err(RecvTimeoutError::Disconnected) => {
                    std::thread::sleep(left);
                    return None;
                }
            }
        }
    }
}

/// How a turn ends that got the `interrupt` `id`, with the requests `asks` open. The last line is its
/// `result`.
fn aborted(id: &Value, session_id: &str, input: &mut Input<impl Fn(&str)>) -> Vec<Value> {
    use serde_json::json;
    let mut lines = vec![];
    let asks = std::mem::take(&mut input.asks);
    for task in input.shells.end_agents() {
        if !asks.iter().any(|a| a["request"]["agent_id"] == *task) {
            lines.push(
                json!({"type": "system", "subtype": "task_notification", "task_id": task,
                "status": "stopped", "summary": "stopped"}),
            );
        }
    }
    let (mut said, mut reason) = ("[Request interrupted by user]", "aborted_streaming");
    for ask in asks {
        lines.push(json!({"type": "control_cancel_request", "request_id": ask["request_id"]}));
        let task = &ask["request"]["agent_id"];
        if task.is_string() {
            lines.push(
                json!({"type": "system", "subtype": "task_updated", "task_id": task,
                "patch": {"status": "killed"}}),
            );
            lines.push(
                json!({"type": "system", "subtype": "task_notification", "task_id": task,
                "status": "stopped", "summary": "stopped"}),
            );
            continue;
        }
        (said, reason) = (
            "[Request interrupted by user for tool use]",
            "aborted_tools",
        );
        lines.push(
            json!({"type": "user", "session_id": session_id, "parent_tool_use_id": null,
            "message": {"role": "user", "content": [{"type": "tool_result", "is_error": true,
                "tool_use_id": ask["request"]["tool_use_id"],
                "content": "The user doesn't want to proceed with this tool use."}]}}),
        );
    }
    lines.extend([
        json!({"type": "control_response", "response": {"subtype": "success", "request_id": id,
            "response": {"still_queued": []}}}),
        json!({"type": "user", "session_id": session_id, "parent_tool_use_id": null, "message": {
            "role": "user", "content": [{"type": "text", "text": said}]}}),
        json!({"type": "result", "subtype": "error_during_execution", "is_error": true,
            "terminal_reason": reason, "session_id": session_id,
            "total_cost_usd": 0.0031, "permission_denials": [], "usage": {"input_tokens": 0,
            "output_tokens": 0}, "errors": ["[ede_diagnostic] result_type=user"],
            "model_usage_since_last_result": {"claude-haiku-5-5": {"costUSD": 0.0031}}}),
    ]);
    lines
}

fn main() {
    let log_path = std::env::var_os("FAKE_CLAUDE_LOG");
    let log = |line: &str| {
        if let Some(p) = &log_path {
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(p)
                .expect("open log");
            // In one write: it may be killed at any time, and the next process goes on in this file.
            let line = format!("{line}\n");
            f.write_all(line.as_bytes()).expect("write log");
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
    let delay = millis("FAKE_CLAUDE_DELAY_MS");
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let session_id = format!("fake-{}-{nanos}", std::process::id());

    if std::env::var_os("FAKE_CLAUDE_NO_READ").is_some() {
        std::thread::sleep(Duration::from_secs(600));
        return;
    }
    let mut input = Input::new(&log);
    if !next_message(&mut input, &mut std::io::stdout(), &mut None, &session_id) {
        eprintln!("fake-claude: no prompt on stdin");
        std::process::exit(1);
    }

    let mut out = damage::Damaged::new(std::io::stdout().lock());
    let mut idle = std::env::var_os("FAKE_CLAUDE_IDLE_FIXTURE");
    let later = std::env::var_os("FAKE_CLAUDE_LATER_FIXTURE")
        .map(|p| std::fs::read_to_string(p).expect("read FAKE_CLAUDE_LATER_FIXTURE"));
    let mut turn_no = 0;
    loop {
        turn_no += 1;
        let uuid = format!("u-{session_id}-{turn_no}");
        let fixture = match &later {
            Some(later) if turn_no > 1 => later,
            _ => &fixture,
        };
        match replay(fixture, &session_id, &uuid, delay, &mut input, &mut out) {
            Over::Result => {}
            Over::Interrupted(id) => aborted(&id, &session_id, &mut input)
                .iter()
                .for_each(|v| say(&mut out, v)),
            Over::NoResult => {
                // Exit like a crashed CLI would.
                eprintln!("fake-claude: fixture ended without a result");
                std::process::exit(2);
            }
        }
        if !next_message(&mut input, &mut out, &mut idle, &session_id) {
            log("exit"); // stdin closed: the daemon is done with this process
            return;
        }
    }
}

/// What the variable `var` says; none if it is not set.
fn millis(var: &str) -> Duration {
    (std::env::var(var).ok())
        .and_then(|s| s.parse().ok())
        .map_or(Duration::ZERO, Duration::from_millis)
}

fn say(out: &mut impl Write, v: &Value) {
    writeln!(out, "{v}")
        .and_then(|_| out.flush())
        .expect("stdout");
}

/// Why a turn is over.
enum Over {
    Result,
    /// By the `interrupt` with this id.
    Interrupted(Value),
    /// The fixture has no `result`.
    NoResult,
}

/// One turn: the fixture, line by line.
fn replay(
    fixture: &str,
    session_id: &str,
    uuid: &str,
    pause: Duration,
    input: &mut Input<impl Fn(&str)>,
    out: &mut impl Write,
) -> Over {
    for raw in fixture.lines().filter(|l| !l.trim().is_empty()) {
        if let Some(id) = input.interrupted(pause) {
            return Over::Interrupted(id);
        }
        let mut v: Value = serde_json::from_str(raw).expect("fixture lines are JSON");
        if v.get("session_id").is_some() {
            v["session_id"] = session_id.into();
        }
        if v["type"] == "assistant" {
            v["uuid"] = uuid.into();
        }
        say(out, &v);
        input.shells.started(&v, out);
        input.shells.look(out);
        if v["type"] == "result" {
            return Over::Result;
        }
        if v["type"] != "control_request" {
            continue;
        }
        let id = v["request_id"].clone();
        input.asks.push(v);
        while input.asks.iter().any(|a| a["request_id"] == id) {
            let Some(line) = input.next() else {
                eprintln!("fake-claude: stdin closed while waiting for a control_response");
                std::process::exit(1);
            };
            if let Some(id) = input.interrupt(&line) {
                return Over::Interrupted(id);
            }
        }
    }
    if std::env::var_os("FAKE_CLAUDE_HOLD").is_some() {
        while let Some(line) = input.next() {
            if let Some(id) = input.interrupt(&line) {
                return Over::Interrupted(id);
            }
        }
    }
    Over::NoResult
}

/// The `interrupt` `id` came while no turn runs: it ends the agents, without a turn (recorded
/// 2026-12-22, CLI 2.1.356).
fn stopped_between_turns(id: &Value, input: &mut Input<impl Fn(&str)>, out: &mut impl Write) {
    use serde_json::json;
    for ask in std::mem::take(&mut input.asks) {
        let gone = json!({"type": "control_cancel_request", "request_id": ask["request_id"]});
        say(out, &gone);
    }
    for task in input.shells.end_agents() {
        let killed = json!({"type": "system", "subtype": "task_updated", "task_id": task,
            "patch": {"status": "killed"}});
        let over = json!({"type": "system", "subtype": "task_notification", "task_id": task,
            "status": "stopped", "summary": "Job"});
        say(out, &killed);
        say(out, &over);
    }
    input.shells.list(out);
    let done = json!({"type": "control_response", "response": {"subtype": "success",
        "request_id": id, "response": {"still_queued": []}}});
    say(out, &done);
}

/// The answer to `request` as the variable `var` says; `None`: none comes. `wrap` makes the whole
/// answer from what the file holds.
fn told(var: &str, request: &Value, wrap: impl Fn(Value) -> Value) -> Option<Value> {
    let path = std::env::var(var).unwrap_or_default();
    if path == "silent" {
        return None;
    }
    let mut answer = match std::fs::read_to_string(&path) {
        Ok(text) => wrap(serde_json::from_str(&text).expect("JSON")),
        Err(_) => serde_json::json!({"type": "control_response", "response": {
            "subtype": "error", "error": format!("fake: no {var}")}}),
    };
    answer["response"]["request_id"] = request["request_id"].clone();
    Some(answer)
}

/// Outside of turns: answers requests until the next message. False: stdin is closed.
fn next_message(
    input: &mut Input<impl Fn(&str)>,
    out: &mut impl Write,
    idle: &mut Option<std::ffi::OsString>,
    session_id: &str,
) -> bool {
    loop {
        input.shells.look(out);
        if let Some(due) = input.shells.owed.pop_front() {
            std::thread::sleep(millis("FAKE_CLAUDE_OWN_DELAY_MS"));
            if let Some(sign) = std::env::var_os("FAKE_CLAUDE_OWN_SIGN") {
                while !std::path::Path::new(&sign).exists() {
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
            own_turn(input, out, session_id, due);
            continue;
        }
        let wait = input.shells.wait();
        let line = match input.next_within(wait) {
            Ok(line) => line,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return false,
        };
        let r: Value = serde_json::from_str(&line).unwrap_or_default();
        if r["type"] == "user" {
            return true;
        }
        // Without an agent: not recorded, so it says nothing.
        if input.shells.has_agents()
            && let Some(id) = input.interrupt(&line)
        {
            stopped_between_turns(&id, input, out);
            continue;
        }
        if r["request"]["subtype"] == "stop_task" {
            let task = r["request"]["task_id"].as_str().unwrap_or_default();
            input.shells.stop(task, out);
        }
        let whole = |answer| {
            serde_json::json!({"type": "control_response",
                "response": {"subtype": "success", "response": answer}})
        };
        if r["request"]["subtype"] == "get_usage"
            && let Some(answer) = told("FAKE_CLAUDE_USAGE", &r, whole)
        {
            say(out, &answer);
        }
        if r["request"]["subtype"] == "initialize" {
            let answer = match std::env::var_os("FAKE_CLAUDE_MODELS") {
                Some(_) => told("FAKE_CLAUDE_MODELS", &r, whole),
                None => {
                    let mut answer = whole(serde_json::from_str(INITIALIZE).expect("JSON"));
                    answer["response"]["request_id"] = r["request_id"].clone();
                    Some(answer)
                }
            };
            if let Some(answer) = answer {
                say(out, &answer);
            }
        }
        if r["request"]["subtype"] != "get_context_usage" {
            continue;
        }
        let Some(answer) = told("FAKE_CLAUDE_CONTEXT", &r, |whole| whole) else {
            wake(idle, input, out); // while the daemon still waits for the answer
            continue;
        };
        say(out, &answer);
        if idle.is_some() {
            std::thread::sleep(Duration::from_millis(400));
            wake(idle, input, out);
        }
    }
}

/// The tasks in the background (`FAKE_CLAUDE_SHELLS`).
#[derive(Default)]
struct Shells {
    running: Vec<Value>,
    /// The turns of the CLI's own that are due.
    owed: VecDeque<Due>,
}

struct Due {
    origin: Value,
    empty: bool,
}

impl Shells {
    fn started(&mut self, v: &Value, out: &mut impl Write) {
        if v["subtype"] == "task_started" && v["is_backgrounded"] == true {
            self.running
                .push(serde_json::json!({"task_id": v["task_id"], "task_type": v["task_type"]}));
            self.list(out);
        }
    }

    fn list(&self, out: &mut impl Write) {
        let list = serde_json::json!({"type": "system", "subtype": "background_tasks_changed",
            "tasks": self.running});
        say(out, &list);
    }

    fn has_agents(&self) -> bool {
        self.running.iter().any(|t| t["task_type"] != "local_bash")
    }

    fn end_agents(&mut self) -> Vec<String> {
        let agents = self
            .running
            .extract_if(.., |t| t["task_type"] != "local_bash");
        agents.map(|t| id_of(&t)).collect()
    }

    /// How long nobody has to look for an end.
    fn wait(&self) -> Duration {
        if self.running.is_empty() {
            Duration::from_secs(3600)
        } else {
            Duration::from_millis(10)
        }
    }

    /// Tells the ends of those that have ended.
    fn look(&mut self, out: &mut impl Write) {
        let Some(dir) = std::env::var_os("FAKE_CLAUDE_SHELLS") else {
            return;
        };
        let hands_back = std::env::var_os("FAKE_CLAUDE_HANDBACK").is_some();
        for running in self.running.clone() {
            let task = id_of(&running);
            let file = std::path::Path::new(&dir).join(format!("{task}.end"));
            let Some(code) = (std::fs::read_to_string(file).ok())
                .and_then(|code| code.trim().parse::<i32>().ok())
            else {
                continue;
            };
            let (status, how) = match code {
                0 => ("completed", "completed (exit code 0)".to_owned()),
                n => ("failed", format!("failed with exit code {n}")),
            };
            self.end(&task, status, &how, out);
            let empty = hands_back && running["task_type"] != "local_bash";
            if empty {
                self.owed.push_back(Due {
                    origin: serde_json::json!({"kind": "peer", "from": task, "handback": true}),
                    empty: false,
                });
            }
            let run = format!("run-{task}");
            self.owed.push_back(Due {
                origin: serde_json::json!({"kind": "task-notification", "runId": run}),
                empty,
            });
        }
    }

    fn stop(&mut self, task: &str, out: &mut impl Write) {
        if self.running.iter().any(|t| t["task_id"] == *task) {
            self.end(task, "stopped", "was stopped", out);
        }
    }

    fn end(&mut self, task: &str, status: &str, how: &str, out: &mut impl Write) {
        self.running.retain(|t| t["task_id"] != *task);
        say(
            out,
            &serde_json::json!({"type": "system", "subtype": "task_notification", "task_id": task,
                "run_id": format!("run-{task}"), "status": status, "output_file": "",
                "summary": format!("Background command \"Wait\" {how}")}),
        );
        self.list(out);
    }
}

fn id_of(task: &Value) -> String {
    task["task_id"].as_str().expect("a task id").to_owned()
}

/// A turn of the CLI's own: it tells the model what has ended.
fn own_turn(input: &mut Input<impl Fn(&str)>, out: &mut impl Write, session_id: &str, due: Due) {
    use serde_json::json;
    let Due { origin, empty } = due;
    if empty {
        say(
            out,
            &json!({"type": "system", "subtype": "init", "session_id": session_id, "model": "m"}),
        );
        say(
            out,
            &json!({"type": "result", "subtype": "success", "is_error": false, "result": "",
                "num_turns": 0, "session_id": session_id, "total_cost_usd": 0.05,
                "model_usage_since_last_result": {}, "origin": origin}),
        );
        return;
    }
    if let Some(path) = std::env::var_os("FAKE_CLAUDE_OWN_FIXTURE") {
        let lines = std::fs::read_to_string(path).expect("read FAKE_CLAUDE_OWN_FIXTURE");
        let with_origin = |line: &str| {
            let mut v: Value = serde_json::from_str(line).expect("fixture lines are JSON");
            if v["type"] == "result" {
                v["origin"] = origin.clone();
            }
            v.to_string()
        };
        let lines: Vec<String> = lines.lines().map(with_origin).collect();
        let pause = Duration::ZERO;
        match replay(&lines.join("\n"), session_id, "u-own", pause, input, out) {
            Over::Result => {}
            Over::Interrupted(id) => {
                let mut lines = aborted(&id, session_id, input);
                lines.last_mut().expect("a result")["origin"] = origin;
                lines.iter().for_each(|v| say(out, v));
            }
            Over::NoResult => std::process::exit(2),
        }
        return;
    }
    say(
        out,
        &json!({"type": "system", "subtype": "init", "session_id": session_id, "model": "m"}),
    );
    say(
        out,
        &json!({"type": "assistant", "parent_tool_use_id": null, "session_id": session_id,
            "uuid": "u-own", "message": {"content": [{"type": "text", "text": "OWN TURN"}]}}),
    );
    if let Some(id) = input.interrupted(Duration::from_secs(5)) {
        let mut lines = aborted(&id, session_id, input);
        lines.last_mut().expect("a result")["origin"] = origin;
        lines.iter().for_each(|v| say(out, v));
    } else {
        say(
            out,
            &json!({"type": "result", "subtype": "success", "is_error": false, "result": "OWN TURN",
                "session_id": session_id, "total_cost_usd": 0.02, "origin": origin}),
        );
    }
}

/// Writes the idle fixture, once: a turn nobody sent for.
fn wake(
    idle: &mut Option<std::ffi::OsString>,
    input: &mut Input<impl Fn(&str)>,
    out: &mut impl Write,
) {
    let Some(p) = idle.take() else { return };
    for l in std::fs::read_to_string(p).expect("idle fixture").lines() {
        let v: Value = serde_json::from_str(l).unwrap_or_default();
        if v["type"] == "control_request" {
            input.asks.push(v);
        }
        let _ = writeln!(out, "{l}").and_then(|_| out.flush());
    }
}
